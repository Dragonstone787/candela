//! The BIOS method through WMI, on Windows (section 3.2): a method of the class
//! `hpqbintm` in `root\wmi`, called on its one instance with an input object of the
//! class `hpqbdatain`. It is reached only through the gate ([`super::gate::Gated`]),
//! which hands it a one-shot [`Pass`] for each call it let through; this file only
//! hands the call's form ([`super::form::form`]) to WMI as it is, and reads the answer.
//!
//! Each call sets up COM on its own thread and connects to WMI afresh (each call runs
//! on a thread of its own, and WMI's objects can't be kept across threads). Two calls
//! are never made at once: the gate lets the next out only when the last came back
//! (`gate::Process`), waiting for it no longer than its deadline.

use super::form::{CLASS, CODE, DATA, INPUT, INPUT_CLASS, INSTANCE, NAMESPACE, OUTPUT, Value, form};
use super::gate::{Answer, Bios, Pass};
use std::mem::ManuallyDrop;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoSetProxyBlanket,
    CoUninitialize, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::Ole::{
    SafeArrayAccessData, SafeArrayCreateVector, SafeArrayDestroy, SafeArrayGetLBound, SafeArrayGetUBound,
    SafeArrayUnaccessData,
};
use windows::Win32::System::Variant::{
    VARENUM, VARIANT, VT_ARRAY, VT_EMPTY, VT_I4, VT_NULL, VT_UI1, VT_UI4, VT_UNKNOWN, VariantClear,
};
use windows::Win32::System::Wmi::{
    IWbemClassObject, IWbemLocator, IWbemServices, WBEM_FLAG_RETURN_WBEM_COMPLETE, WbemLocator,
};
use windows::core::{BSTR, HSTRING, IUnknown, Interface, PCWSTR};

/// Windows' authentication for the connection: NTLM, without authorisation service.
const AUTHN_WINNT: u32 = 10;
const AUTHZ_NONE: u32 = 0;

/// The WMI call.
#[derive(Clone)]
pub(super) struct Wmi;

impl Bios for Wmi {
    fn call(&mut self, pass: Pass) -> Result<Answer, String> {
        let _com = Com::init();
        let services = connect()?;
        // One call, once: never tried again here, whatever comes back. A call that
        // failed may still have reached the BIOS (a write may be stored), and anything
        // but return code 0 means "stop using the keyboard" (section 3.2): whether
        // anything goes out after it is the gate's and the driver's, which end its use.
        // SAFETY: COM calls on the interfaces made here, on this thread, with COM set up;
        // every VARIANT is cleared by its guard.
        unsafe { exec(&services, &pass) }.map_err(|e| format!("the WMI call {} failed: {e}", pass.call().method().name()))
    }
}

/// Whether the computer has the class (part of section 2.2's look before the first
/// write): its definition is read, nothing is called.
pub(super) fn has_class() -> Result<(), String> {
    let _com = Com::init();
    let services = connect()?;
    // SAFETY: a COM call on the interface made here.
    unsafe { class(&services, CLASS) }
        .map(drop)
        .map_err(|e| format!("it has no WMI class {CLASS} in {NAMESPACE} ({e})"))
}

/// COM on this thread while it lives (a thread set up for COM another way keeps that).
struct Com(bool);

impl Com {
    fn init() -> Self {
        // SAFETY: balanced by CoUninitialize in drop when it succeeded.
        Com(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: matches the successful CoInitializeEx above.
            unsafe { CoUninitialize() };
        }
    }
}

/// A VARIANT that is cleared when it goes.
struct Var(VARIANT);

impl Var {
    fn empty() -> Self {
        Var(VARIANT::default())
    }

    fn kind(&self) -> VARENUM {
        // SAFETY: `vt` is set in every VARIANT (0 in an empty one).
        unsafe { self.0.Anonymous.Anonymous.vt }
    }

    /// A 32-bit integer, as WMI takes its `uint32`.
    fn int(value: u32) -> Self {
        let mut v = Var::empty();
        // SAFETY: the type and the value that goes with it.
        unsafe {
            let inner = &mut *v.0.Anonymous.Anonymous;
            inner.vt = VT_I4;
            inner.Anonymous.lVal = value as i32;
        }
        v
    }

    /// An array of bytes.
    fn bytes(data: &[u8]) -> Result<Self, String> {
        let len = u32::try_from(data.len()).map_err(|_| "too many bytes".to_string())?;
        // SAFETY: a vector of `len` bytes, filled while it is locked, then owned by the
        // VARIANT, whose guard destroys it.
        unsafe {
            let array = SafeArrayCreateVector(VT_UI1, 0, len);
            if array.is_null() {
                return Err("no memory for an array".into());
            }
            let mut at = std::ptr::null_mut();
            if let Err(e) = SafeArrayAccessData(array, &mut at) {
                let _ = SafeArrayDestroy(array);
                return Err(e.to_string());
            }
            std::ptr::copy_nonoverlapping(data.as_ptr(), at.cast::<u8>(), data.len());
            let _ = SafeArrayUnaccessData(array);
            let mut v = Var::empty();
            let inner = &mut *v.0.Anonymous.Anonymous;
            inner.vt = VARENUM(VT_ARRAY.0 | VT_UI1.0);
            inner.Anonymous.parray = array;
            Ok(v)
        }
    }

    /// An object, for an embedded-object property.
    fn object(object: &IWbemClassObject) -> Result<Self, String> {
        let unknown: IUnknown = object.cast().map_err(|e| e.to_string())?;
        let mut v = Var::empty();
        // SAFETY: the type and the reference that goes with it, released by the guard.
        unsafe {
            let inner = &mut *v.0.Anonymous.Anonymous;
            inner.vt = VT_UNKNOWN;
            inner.Anonymous.punkVal = ManuallyDrop::new(Some(unknown));
        }
        Ok(v)
    }

    /// The integer it holds.
    fn as_int(&self) -> Result<u32, String> {
        // SAFETY: the value read is the one its type names.
        unsafe {
            let inner = &self.0.Anonymous.Anonymous;
            match inner.vt {
                VT_I4 => Ok(inner.Anonymous.lVal as u32),
                VT_UI4 => Ok(inner.Anonymous.ulVal),
                other => Err(format!("an integer of type {} expected", other.0)),
            }
        }
    }

    /// The bytes it holds; none for a property that is empty.
    fn as_bytes(&self) -> Result<Vec<u8>, String> {
        let kind = self.kind();
        if kind == VT_NULL || kind == VT_EMPTY {
            return Ok(Vec::new());
        }
        if kind != VARENUM(VT_ARRAY.0 | VT_UI1.0) {
            return Err(format!("an array of bytes expected, not type {}", kind.0));
        }
        // SAFETY: an array of bytes, read between its bounds while it is locked.
        unsafe {
            let array = self.0.Anonymous.Anonymous.Anonymous.parray;
            if array.is_null() {
                return Ok(Vec::new());
            }
            let low = SafeArrayGetLBound(array, 1).map_err(|e| e.to_string())?;
            let high = SafeArrayGetUBound(array, 1).map_err(|e| e.to_string())?;
            let len = usize::try_from(i64::from(high) - i64::from(low) + 1).unwrap_or(0);
            let mut at = std::ptr::null_mut();
            SafeArrayAccessData(array, &mut at).map_err(|e| e.to_string())?;
            let out = std::slice::from_raw_parts(at.cast::<u8>(), len).to_vec();
            let _ = SafeArrayUnaccessData(array);
            Ok(out)
        }
    }

    /// The object it holds.
    fn as_object(&self) -> Result<IWbemClassObject, String> {
        if self.kind() != VT_UNKNOWN {
            return Err(format!("an object expected, not type {}", self.kind().0));
        }
        // SAFETY: an object reference, as its type says; cloned, so the guard still
        // releases its own.
        let unknown = unsafe { (*self.0.Anonymous.Anonymous.Anonymous.punkVal).clone() };
        unknown.ok_or("no object".to_string())?.cast().map_err(|e| e.to_string())
    }
}

impl Drop for Var {
    fn drop(&mut self) {
        // SAFETY: frees what the VARIANT owns (an array, an object reference).
        let _ = unsafe { VariantClear(&mut self.0) };
    }
}

/// A connection to `root\wmi` that calls as this process.
fn connect() -> Result<IWbemServices, String> {
    // SAFETY: COM calls on the interfaces made here; COM is set up on this thread.
    unsafe {
        let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| format!("WMI isn't there ({e})"))?;
        let none = BSTR::new();
        let services = locator
            .ConnectServer(&BSTR::from(NAMESPACE), &none, &none, &none, 0, &none, None)
            .map_err(|e| format!("can't connect to {NAMESPACE} ({e})"))?;
        CoSetProxyBlanket(
            &services,
            AUTHN_WINNT,
            AUTHZ_NONE,
            PCWSTR::null(),
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        )
        .map_err(|e| format!("can't set up the connection to {NAMESPACE} ({e})"))?;
        Ok(services)
    }
}

/// The definition of class `name`.
unsafe fn class(services: &IWbemServices, name: &str) -> windows::core::Result<IWbemClassObject> {
    let mut found = None;
    // SAFETY: the caller's.
    unsafe { services.GetObject(&BSTR::from(name), WBEM_FLAG_RETURN_WBEM_COMPLETE, None, Some(&mut found), None)? };
    found.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_POINTER))
}

/// Sets property `name` of `object` to `value`.
unsafe fn put(object: &IWbemClassObject, name: &str, value: &Var) -> Result<(), String> {
    // SAFETY: the caller's; the name lives through the call.
    unsafe { object.Put(&HSTRING::from(name), 0, &value.0, 0) }.map_err(|e| format!("{name}: {e}"))
}

/// Property `name` of `object`.
unsafe fn get(object: &IWbemClassObject, name: &str) -> Result<Var, String> {
    let mut value = Var::empty();
    // SAFETY: the caller's; the VARIANT is the guard's, cleared when it goes.
    unsafe { object.Get(&HSTRING::from(name), 0, &mut value.0, None, None) }.map_err(|e| format!("{name}: {e}"))?;
    Ok(value)
}

/// Makes the call `pass` lets out, in its form ([`form`], made here from the pass and
/// nothing else): the input object with its properties as the form has them, the
/// method's parameters with it, the call on the instance, and the answer's return code
/// and data.
unsafe fn exec(services: &IWbemServices, pass: &Pass) -> Result<Answer, String> {
    let form = form(pass.call())?;
    let method = form.method();
    // SAFETY: the caller's.
    unsafe {
        let input = class(services, INPUT_CLASS)
            .and_then(|c| c.SpawnInstance(0))
            .map_err(|e| format!("{INPUT_CLASS}: {e}"))?;
        for (name, value) in form.properties() {
            let value = match value {
                Value::Bytes(bytes) => Var::bytes(bytes)?,
                Value::Int(int) => Var::int(*int),
            };
            put(&input, name, &value)?;
        }
        let bios = class(services, CLASS).map_err(|e| format!("{CLASS}: {e}"))?;
        let mut takes = None;
        bios.GetMethod(&HSTRING::from(method), 0, &mut takes, std::ptr::null_mut())
            .map_err(|e| format!("{method}: {e}"))?;
        let params = takes
            .ok_or(format!("{method} takes nothing"))?
            .SpawnInstance(0)
            .map_err(|e| format!("{method}: {e}"))?;
        put(&params, INPUT, &Var::object(&input)?)?;
        let mut out = None;
        services
            .ExecMethod(
                &BSTR::from(INSTANCE),
                &BSTR::from(method),
                WBEM_FLAG_RETURN_WBEM_COMPLETE,
                None,
                &params,
                Some(&mut out),
                None,
            )
            .map_err(|e| e.to_string())?;
        let out = out.ok_or("no answer".to_string())?;
        let outdata = get(&out, OUTPUT)?.as_object()?;
        let code = get(&outdata, CODE)?.as_int()?;
        // The method without an answer may have no data at all (question 7).
        let data = match get(&outdata, DATA) {
            Ok(v) => v.as_bytes()?,
            Err(_) if form.answer_len() == 0 => Vec::new(),
            Err(e) => return Err(e),
        };
        Ok(Answer { code, data })
    }
}
