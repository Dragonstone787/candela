//! The plugin objects' COM identity, laid down by hand so the audio engine can
//! aggregate them (docs/protocols/windows-render-apo.md, section 3.2, which
//! corrects sections 3.2, 3.7 and 13.7 of the capture description: three dated
//! write-ups say the engine creates system-effect objects with an outer object of
//! its own and asks for IUnknown, and that an object refusing that never loads).
//! COM's rules for an object that can be aggregated, as that section gives them:
//!
//! - The class factory accepts an outer object only when IUnknown is asked for,
//!   and answers CLASS_E_NOAGGREGATION otherwise ([`create`]).
//! - The object keeps an inner IUnknown that doesn't delegate: it owns the
//!   reference count and answers Query Interface for all the object's
//!   interfaces.
//! - The three IUnknown entries of every other interface forward to the
//!   controlling unknown: the outer object's IUnknown, or, without an outer
//!   object, the inner unknown (the object is then its own outer).
//! - The object holds no counted reference to the outer object: the outer
//!   object owns the inner unknown and releases it when it goes.
//!
//! `windows-core`'s `implement` attribute builds objects that can't be
//! aggregated, so the layout is written here. An object is: one table pointer
//! per interface (a "face"), the inner unknown's table pointer, the controlling
//! unknown, the count, then the content. A COM interface pointer is the address
//! of one of those table pointers, and each entry finds the object by stepping
//! back over the pointers before its own. That stepping, the reads through
//! another object's table and freeing the box are the only unsafe parts. This
//! file builds and is tested on every platform, with stand-ins for the three
//! Windows types it needs; the interfaces' own tables are in `com.rs`.

use std::ffi::c_void;
use std::marker::PhantomData;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU32, Ordering, fence};

#[cfg(not(windows))]
pub use stand_in::{GUID, HRESULT, Unknown};
#[cfg(windows)]
pub use windows_core::{GUID, HRESULT, IUnknown_Vtbl as Unknown};

/// IUnknown's interface id.
pub const IUNKNOWN: u128 = 0x0000_0000_0000_0000_c000_0000_0000_0046;

pub const S_OK: HRESULT = HRESULT(0);
pub const E_NOINTERFACE: HRESULT = HRESULT(0x8000_4002_u32 as i32);
pub const E_POINTER: HRESULT = HRESULT(0x8000_4003_u32 as i32);
pub const CLASS_E_NOAGGREGATION: HRESULT = HRESULT(0x8004_0110_u32 as i32);

/// How many interfaces besides IUnknown an object has: Candela's plugin objects
/// have I Audio Processing Object, its Configuration and RT interfaces, and I
/// Audio System Effects 2, which answers for I Audio System Effects as well.
pub const FACES: usize = 4;

/// The part of an object before its content, the same for every content.
#[repr(C)]
struct Header {
    /// One table pointer per face. Each table begins with [`forwarding`].
    faces: [*const c_void; FACES],
    /// The inner unknown's table pointer, right after the faces.
    inner: *const Unknown,
    /// The controlling unknown: the outer object's IUnknown, or the inner
    /// unknown's own address. Set once, before the object is handed out.
    outer: *mut c_void,
    count: AtomicU32,
}

#[repr(C)]
struct Object<T> {
    header: Header,
    content: T,
}

/// What an object holds, and the tables of its interfaces.
pub trait Content: Send + Sync + Sized + 'static {
    /// Each face's table: a COM interface table whose IUnknown entries are
    /// [`forwarding`] for that face's own index.
    const TABLES: [*const c_void; FACES];
    /// The face that answers for interface `iid`, if the object has it (never
    /// asked for IUnknown's id).
    fn face(iid: &GUID) -> Option<usize>;
}

/// Where the object starts, from the address of its table pointer number `index`
/// (a face, or [`FACES`] for the inner unknown).
///
/// # Safety
/// `this` is that address in a live object.
unsafe fn start(this: *mut c_void, index: usize) -> *mut c_void {
    // SAFETY: the table pointers are the object's first fields, one after the
    // other without gaps (`repr(C)`, all the same size): `index` of them back
    // is the start, inside the same allocation.
    unsafe { this.cast::<*const c_void>().sub(index).cast() }
}

/// The header of the object `this` points into (as [`start`]).
///
/// # Safety
/// As [`start`]; the object outlives the reference.
unsafe fn header<'a>(this: *mut c_void, index: usize) -> &'a Header {
    // SAFETY: every object begins with its header.
    unsafe { &*start(this, index).cast::<Header>() }
}

/// The content of the object behind face `index`.
///
/// # Safety
/// `this` is face `index` of a live object holding a `T`, which outlives the
/// reference (COM's rule: whoever calls holds a reference).
pub unsafe fn content<'a, T: Content>(this: *mut c_void, index: usize) -> &'a T {
    // SAFETY: as above; only shared references are ever made to the content.
    unsafe { &(*start(this, index).cast::<Object<T>>()).content }
}

/// The IUnknown table of the COM object at `unknown`.
///
/// # Safety
/// `unknown` is a live COM interface pointer.
unsafe fn table<'a>(unknown: *mut c_void) -> &'a Unknown {
    // SAFETY: every COM interface pointer points at its table pointer, and
    // every table begins with IUnknown's three entries.
    unsafe { &**unknown.cast::<*const Unknown>() }
}

/// The IUnknown entries of face `I`'s table: they forward to the controlling
/// unknown.
pub const fn forwarding<const I: usize>() -> Unknown {
    Unknown { QueryInterface: forward_query::<I>, AddRef: forward_add_ref::<I>, Release: forward_release::<I> }
}

// SAFETY (the three below): COM calls a face's entries with that face's
// address; the controlling unknown lives as long as the object does (the outer
// object owns it, or it is the object's own inner unknown).
unsafe extern "system" fn forward_query<const I: usize>(this: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    let outer = unsafe { header(this, I) }.outer;
    unsafe { (table(outer).QueryInterface)(outer, iid, out) }
}

unsafe extern "system" fn forward_add_ref<const I: usize>(this: *mut c_void) -> u32 {
    let outer = unsafe { header(this, I) }.outer;
    unsafe { (table(outer).AddRef)(outer) }
}

unsafe extern "system" fn forward_release<const I: usize>(this: *mut c_void) -> u32 {
    let outer = unsafe { header(this, I) }.outer;
    unsafe { (table(outer).Release)(outer) }
}

/// The inner unknown's table, per content.
struct Inner<T>(PhantomData<T>);

impl<T: Content> Inner<T> {
    const TABLE: Unknown = Unknown { QueryInterface: inner_query::<T>, AddRef: inner_add_ref, Release: inner_release::<T> };
}

/// The inner unknown's Query Interface: itself for IUnknown, a face for the
/// object's other interfaces, E_NOINTERFACE for the rest.
///
/// # Safety
/// COM's: `this` is the inner unknown of a live object holding a `T`; `iid` and
/// `out` are valid or null.
unsafe extern "system" fn inner_query<T: Content>(this: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if out.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's out pointer.
    unsafe { *out = null_mut() };
    // SAFETY: the caller's interface id, if not null.
    let Some(iid) = (unsafe { iid.as_ref() }) else {
        return E_POINTER;
    };
    let found = if iid.to_u128() == IUNKNOWN {
        this
    } else {
        match T::face(iid) {
            // SAFETY: face `i` is a table pointer of the same object.
            Some(i) if i < FACES => unsafe { start(this, FACES).cast::<*const c_void>().add(i).cast::<c_void>() },
            _ => return E_NOINTERFACE,
        }
    };
    // COM's rule: counted through the interface handed out, so the inner count
    // for the inner unknown, the controlling unknown's for a face.
    // SAFETY: `found` is a live interface of this object; `out` as above.
    unsafe {
        (table(found).AddRef)(found);
        *out = found;
    }
    S_OK
}

/// # Safety
/// COM's: `this` is the inner unknown of a live object.
unsafe extern "system" fn inner_add_ref(this: *mut c_void) -> u32 {
    // SAFETY: as above.
    unsafe { header(this, FACES) }.count.fetch_add(1, Ordering::Relaxed).wrapping_add(1)
}

/// Frees the object with its last reference.
///
/// # Safety
/// COM's: `this` is the inner unknown of a live object holding a `T`.
unsafe extern "system" fn inner_release<T: Content>(this: *mut c_void) -> u32 {
    // SAFETY: as above. A release past zero is the caller's mistake: ignored,
    // never a second free.
    let before = unsafe { header(this, FACES) }.count.fetch_update(Ordering::Release, Ordering::Relaxed, |n| n.checked_sub(1));
    match before {
        Ok(1) => {
            fence(Ordering::Acquire);
            // SAFETY: the last reference is gone, so nothing reaches the
            // object any more; it was made by `create`'s box.
            drop(unsafe { Box::from_raw(start(this, FACES).cast::<Object<T>>()) });
            0
        }
        Ok(n) => n - 1,
        Err(_) => 0,
    }
}

/// Makes an object holding `content` and hands out its interface `iid` in `out`:
/// the class factory's create call.
///
/// - With an outer object (`outer` not null) only IUnknown may be asked for: the
///   object is aggregated, and `out` gets its inner unknown, the one reference
///   to it, which the outer object keeps. Any other id answers
///   CLASS_E_NOAGGREGATION, and nothing is made.
/// - Without one, `out` gets the interface asked for, or null with
///   E_NOINTERFACE (and the object is gone again).
///
/// The outer object isn't counted: it owns the object, not the other way round.
///
/// # Safety
/// `outer` is null or a live IUnknown, which then owns the object until it
/// releases the inner unknown; `iid` and `out` are valid or null.
pub unsafe fn create<T: Content>(content: T, outer: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if out.is_null() || iid.is_null() {
        return E_POINTER;
    }
    // SAFETY: the caller's pointers, not null.
    let asked = unsafe {
        *out = null_mut();
        (*iid).to_u128()
    };
    if !outer.is_null() && asked != IUNKNOWN {
        return CLASS_E_NOAGGREGATION;
    }
    let object = Box::into_raw(Box::new(Object {
        header: Header { faces: T::TABLES, inner: &Inner::<T>::TABLE, outer: null_mut(), count: AtomicU32::new(1) },
        content,
    }));
    // SAFETY: just made, and not handed out yet.
    let inner = unsafe {
        let inner = (&raw mut (*object).header.inner).cast::<c_void>();
        (*object).header.outer = if outer.is_null() { inner } else { outer };
        inner
    };
    if !outer.is_null() {
        // SAFETY: the caller's out pointer.
        unsafe { *out = inner };
        return S_OK;
    }
    // SAFETY: the object's own inner unknown; the creation's reference goes
    // after the asked-for interface holds its own.
    unsafe {
        let answer = inner_query::<T>(inner, iid, out);
        inner_release::<T>(inner);
        answer
    }
}

/// The three Windows types this file needs, for building and testing it
/// elsewhere: the same layout and names as `windows-core`'s, and the same
/// signatures (`to_u128` takes `&self` there too), so the code above reads
/// the same on both. Hence the names clippy would rather see otherwise.
#[cfg(not(windows))]
#[allow(non_snake_case, clippy::upper_case_acronyms, clippy::wrong_self_convention)]
mod stand_in {
    use std::ffi::c_void;

    #[repr(C)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct GUID {
        pub data1: u32,
        pub data2: u16,
        pub data3: u16,
        pub data4: [u8; 8],
    }

    impl GUID {
        pub const fn from_u128(v: u128) -> GUID {
            GUID { data1: (v >> 96) as u32, data2: (v >> 80) as u16, data3: (v >> 64) as u16, data4: (v as u64).to_be_bytes() }
        }

        pub const fn to_u128(&self) -> u128 {
            ((self.data1 as u128) << 96) | ((self.data2 as u128) << 80) | ((self.data3 as u128) << 64) | (u64::from_be_bytes(self.data4) as u128)
        }
    }

    #[repr(transparent)]
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct HRESULT(pub i32);

    #[repr(C)]
    pub struct Unknown {
        pub QueryInterface: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
        pub AddRef: unsafe extern "system" fn(*mut c_void) -> u32,
        pub Release: unsafe extern "system" fn(*mut c_void) -> u32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;

    /// Made-up interface ids for the probe's four faces, and a fifth that the
    /// last face answers for too (as I Audio System Effects 2 answers for I Audio
    /// System Effects).
    const IDS: [u128; FACES] = [
        0x6a1d_3c20_5b7e_4f19_8c42_0d9e_7a31_b5f6,
        0x2f8b_91c4_0e6d_4a73_b5d2_9c18_4e07_a3c1,
        0xc4e0_7a12_93bd_4e58_a160_5f2d_8b9c_0e47,
        0x8d35_b6f1_2c49_47e0_9a7b_e1c3_5d60_f892,
    ];
    const ALSO_LAST: u128 = 0x51b7_e0a9_c3d2_4f86_b014_7e6a_92c5_d3b8;
    const OTHER: u128 = 0x0a9f_c3e1_7d54_4b26_8e30_b2c7_195d_f6a4;

    struct Probe(Arc<AtomicUsize>);

    impl Drop for Probe {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    impl Probe {
        const F0: Unknown = forwarding::<0>();
        const F1: Unknown = forwarding::<1>();
        const F2: Unknown = forwarding::<2>();
        const F3: Unknown = forwarding::<3>();
    }

    impl Content for Probe {
        const TABLES: [*const c_void; FACES] = [
            &Probe::F0 as *const Unknown as *const c_void,
            &Probe::F1 as *const Unknown as *const c_void,
            &Probe::F2 as *const Unknown as *const c_void,
            &Probe::F3 as *const Unknown as *const c_void,
        ];

        fn face(iid: &GUID) -> Option<usize> {
            let iid = iid.to_u128();
            if iid == ALSO_LAST { Some(3) } else { IDS.iter().position(|i| *i == iid) }
        }
    }

    fn query(p: *mut c_void, iid: u128) -> Result<*mut c_void, HRESULT> {
        let mut out = std::ptr::dangling_mut::<c_void>();
        // SAFETY: a live interface of the test's own.
        let hr = unsafe { (table(p).QueryInterface)(p, &GUID::from_u128(iid), &mut out) };
        if hr == S_OK { Ok(out) } else { assert!(out.is_null(), "nothing handed out on failure"); Err(hr) }
    }

    fn add_ref(p: *mut c_void) -> u32 {
        // SAFETY: as above.
        unsafe { (table(p).AddRef)(p) }
    }

    fn release(p: *mut c_void) -> u32 {
        // SAFETY: as above.
        unsafe { (table(p).Release)(p) }
    }

    /// An outer object as the engine's would be: its own count, IUnknown
    /// itself, every other interface from the inner unknown it keeps, which it
    /// releases when it goes.
    #[repr(C)]
    struct Outer {
        table: *const Unknown,
        count: AtomicU32,
        inner: *mut c_void,
    }

    const OUTER: Unknown = Unknown { QueryInterface: outer_query, AddRef: outer_add_ref, Release: outer_release };

    unsafe extern "system" fn outer_query(this: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
        // SAFETY: the test's own outer object and pointers.
        unsafe {
            if (*iid).to_u128() == IUNKNOWN {
                outer_add_ref(this);
                *out = this;
                return S_OK;
            }
            let inner = (*this.cast::<Outer>()).inner;
            (table(inner).QueryInterface)(inner, iid, out)
        }
    }

    unsafe extern "system" fn outer_add_ref(this: *mut c_void) -> u32 {
        // SAFETY: as above.
        unsafe { (*this.cast::<Outer>()).count.fetch_add(1, Ordering::SeqCst) + 1 }
    }

    unsafe extern "system" fn outer_release(this: *mut c_void) -> u32 {
        // SAFETY: as above; the box is freed with the last reference.
        unsafe {
            let left = (*this.cast::<Outer>()).count.fetch_sub(1, Ordering::SeqCst) - 1;
            if left == 0 {
                let outer = Box::from_raw(this.cast::<Outer>());
                (table(outer.inner).Release)(outer.inner);
            }
            left
        }
    }

    fn outer_count(o: *mut c_void) -> u32 {
        // SAFETY: a live outer object of the test's.
        unsafe { (*o.cast::<Outer>()).count.load(Ordering::SeqCst) }
    }

    #[test]
    fn without_an_outer_object_the_object_is_its_own_outer() {
        let drops = Arc::new(AtomicUsize::new(0));
        let mut first = null_mut();
        // SAFETY: the test's own pointers.
        let hr = unsafe { create(Probe(drops.clone()), null_mut(), &GUID::from_u128(IDS[0]), &mut first) };
        assert_eq!(hr, S_OK);
        assert!(!first.is_null());
        // One identity, whatever face it is asked from.
        let unknown = query(first, IUNKNOWN).unwrap();
        let faces: Vec<_> = IDS.iter().map(|id| query(unknown, *id).unwrap()).collect();
        assert_eq!(faces[0], first);
        for f in &faces {
            assert_eq!(query(*f, IUNKNOWN).unwrap(), unknown);
        }
        assert_eq!(query(faces[1], ALSO_LAST).unwrap(), faces[3], "the last face answers for its base interface too");
        // Every face reaches the same content.
        for (i, f) in faces.iter().enumerate() {
            // SAFETY: face `i` of a live object holding a probe.
            assert!(Arc::ptr_eq(&unsafe { content::<Probe>(*f, i) }.0, &drops));
        }
        // Interfaces it hasn't: nothing handed out, nothing counted.
        assert_eq!(query(faces[2], OTHER), Err(E_NOINTERFACE));
        // Every face counts on the one count: 1 + 1 (unknown) + 4 (faces) + 4
        // (their unknowns) + 1 (ALSO_LAST) = 11.
        assert_eq!(add_ref(faces[2]), 12);
        assert_eq!(release(unknown), 11);
        let mut held = vec![faces[2], first];
        held.extend(faces.iter().copied());
        held.extend([unknown; 4]);
        held.push(faces[3]);
        assert_eq!(held.len(), 11);
        for (n, p) in held.into_iter().enumerate() {
            assert_eq!(drops.load(Ordering::SeqCst), 0, "alive while counted");
            assert_eq!(release(p), 10 - n as u32);
        }
        assert_eq!(drops.load(Ordering::SeqCst), 1, "freed with the last reference, once");
    }

    #[test]
    fn an_aggregated_object_counts_on_its_outer_object() {
        let drops = Arc::new(AtomicUsize::new(0));
        let outer = Box::into_raw(Box::new(Outer { table: &OUTER, count: AtomicU32::new(1), inner: null_mut() })).cast::<c_void>();
        let mut inner = null_mut();
        // SAFETY: the test's own pointers; the outer object keeps the inner unknown.
        let hr = unsafe { create(Probe(drops.clone()), outer, &GUID::from_u128(IUNKNOWN), &mut inner) };
        assert_eq!(hr, S_OK);
        // SAFETY: the test's own outer object.
        unsafe { (*outer.cast::<Outer>()).inner = inner };
        assert_eq!(outer_count(outer), 1, "no counted reference on the outer object");
        // The engine asks through its outer object for each interface.
        let faces: Vec<_> = IDS.iter().map(|id| query(outer, *id).unwrap()).collect();
        assert_eq!(outer_count(outer), 5, "faces count on the outer object");
        // The inner count stays the outer object's one reference.
        assert_eq!(add_ref(inner), 2);
        assert_eq!(release(inner), 1);
        // A face's IUnknown is the outer object's; asking a face for another
        // interface goes through the outer object too.
        assert_eq!(query(faces[0], IUNKNOWN).unwrap(), outer);
        assert_eq!(query(faces[0], IDS[2]).unwrap(), faces[2]);
        assert_eq!(query(faces[1], OTHER), Err(E_NOINTERFACE));
        assert_eq!(outer_count(outer), 7);
        assert_eq!(release(faces[2]), 6);
        assert_eq!(release(outer), 5);
        for (n, f) in faces.into_iter().enumerate() {
            assert_eq!(release(f), 4 - n as u32);
        }
        assert_eq!(drops.load(Ordering::SeqCst), 0);
        // The engine's last release: the outer object goes and lets go of the
        // inner unknown, which frees the object.
        assert_eq!(release(outer), 0);
        assert_eq!(drops.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn an_outer_object_may_only_ask_for_iunknown() {
        let drops = Arc::new(AtomicUsize::new(0));
        let outer = Box::into_raw(Box::new(Outer { table: &OUTER, count: AtomicU32::new(1), inner: null_mut() })).cast::<c_void>();
        for id in [IDS[0], IDS[3], OTHER] {
            let mut out = std::ptr::dangling_mut::<c_void>();
            // SAFETY: the test's own pointers.
            let hr = unsafe { create(Probe(drops.clone()), outer, &GUID::from_u128(id), &mut out) };
            assert_eq!(hr, CLASS_E_NOAGGREGATION);
            assert!(out.is_null());
        }
        assert_eq!(drops.load(Ordering::SeqCst), 3, "nothing made is kept");
        assert_eq!(outer_count(outer), 1);
        // Without an outer object, an interface it hasn't: nothing kept either.
        let mut out = null_mut();
        // SAFETY: as above.
        let hr = unsafe { create(Probe(drops.clone()), null_mut(), &GUID::from_u128(OTHER), &mut out) };
        assert_eq!((hr, out), (E_NOINTERFACE, null_mut()));
        assert_eq!(drops.load(Ordering::SeqCst), 4);
        // No out pointer or no id: refused.
        // SAFETY: as above.
        assert_eq!(unsafe { create(Probe(drops.clone()), null_mut(), &GUID::from_u128(IDS[0]), null_mut()) }, E_POINTER);
        // SAFETY: as above.
        assert_eq!(unsafe { create(Probe(drops.clone()), null_mut(), std::ptr::null(), &mut out) }, E_POINTER);
        assert_eq!(drops.load(Ordering::SeqCst), 6);
        // SAFETY: the test's own box, never handed to an object.
        drop(unsafe { Box::from_raw(outer.cast::<Outer>()) });
    }

    #[test]
    fn counting_from_many_threads_frees_once() {
        let drops = Arc::new(AtomicUsize::new(0));
        let mut first = null_mut();
        // SAFETY: the test's own pointers.
        assert_eq!(unsafe { create(Probe(drops.clone()), null_mut(), &GUID::from_u128(IDS[1]), &mut first) }, S_OK);
        let face = first as usize;
        let threads: Vec<_> = (0..4)
            .map(|_| {
                std::thread::spawn(move || {
                    for _ in 0..10_000 {
                        add_ref(face as *mut c_void);
                        release(face as *mut c_void);
                    }
                })
            })
            .collect();
        for t in threads {
            t.join().unwrap();
        }
        assert_eq!(drops.load(Ordering::SeqCst), 0);
        assert_eq!(release(first), 0);
        assert_eq!(drops.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn the_stand_in_guid_reads_as_windows_writes_it() {
        let g = GUID::from_u128(0xfd7f_2b29_24d0_4b5c_b177_592c_39f9_ca10);
        assert_eq!((g.data1, g.data2, g.data3), (0xfd7f_2b29, 0x24d0, 0x4b5c));
        assert_eq!(g.data4, [0xb1, 0x77, 0x59, 0x2c, 0x39, 0xf9, 0xca, 0x10]);
        assert_eq!(g.to_u128(), 0xfd7f_2b29_24d0_4b5c_b177_592c_39f9_ca10);
    }
}
