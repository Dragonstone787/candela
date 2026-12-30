//! The parts of Razer's Chroma SDK interface the library implements: result codes,
//! the structures games pass, the effect types and the device ids. Facts from the
//! SDK's headers (`RzErrors.h`, `RzChromaSDKTypes.h`, `RzChromaSDKDefines.h`).
//!
//! Colours are `COLORREF`/`RZCOLOR`: `0x00BBGGRR`. C enums are `i32`, `DWORD` is
//! `u32`, `RZSIZE` is `size_t` and `wchar_t` is UTF-16.

/// `RZRESULT`.
pub type RzResult = i32;

pub const SUCCESS: RzResult = 0;
pub const INVALID_PARAMETER: RzResult = 87;
pub const DEVICE_NOT_CONNECTED: RzResult = 1167;
pub const NOT_FOUND: RzResult = 1168;
/// `RZRESULT_FAILED` (2147500037, Windows' `E_FAIL`).
pub const FAILED: RzResult = 0x8000_4005_u32 as i32;

/// A Windows `GUID`: device ids (`RZDEVICEID`) and effect ids (`RZEFFECTID`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Guid {
    pub data1: u32,
    pub data2: u16,
    pub data3: u16,
    pub data4: [u8; 8],
}

const fn hex_digit(c: u8) -> u8 {
    match c {
        b'0'..=b'9' => c - b'0',
        b'a'..=b'f' => c - b'a' + 10,
        b'A'..=b'F' => c - b'A' + 10,
        _ => panic!("not a GUID"),
    }
}

impl Guid {
    /// `XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX`, the form in the headers' comments.
    /// Evaluated at compile time for the device table, so a typo fails the build.
    pub const fn parse(text: &str) -> Guid {
        let s = text.as_bytes();
        assert!(s.len() == 36 && s[8] == b'-' && s[13] == b'-' && s[18] == b'-' && s[23] == b'-');
        let mut bytes = [0u8; 16];
        let (mut i, mut n) = (0, 0);
        while i < s.len() {
            if s[i] != b'-' {
                bytes[n / 2] = (bytes[n / 2] << 4) | hex_digit(s[i]);
                n += 1;
            }
            i += 1;
        }
        assert!(n == 32, "not a GUID");
        let b = bytes;
        Guid {
            data1: u32::from_be_bytes([b[0], b[1], b[2], b[3]]),
            data2: u16::from_be_bytes([b[4], b[5]]),
            data3: u16::from_be_bytes([b[6], b[7]]),
            data4: [b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]],
        }
    }
}

/// `APPINFOTYPE`, what `InitSDK` gets (3592 bytes).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AppInfo {
    pub title: [u16; 256],
    pub description: [u16; 1024],
    pub author_name: [u16; 256],
    pub author_contact: [u16; 256],
    pub supported_device: u32,
    pub category: u32,
}

/// `DEVICE_INFO_TYPE`, what `QueryDevice` and `IsConnected` fill in.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeviceInfo {
    /// One of the `DEVICE_*` values.
    pub device_type: i32,
    pub connected: u32,
}

pub const DEVICE_KEYBOARD: i32 = 1;
pub const DEVICE_MOUSE: i32 = 2;
pub const DEVICE_HEADSET: i32 = 3;
pub const DEVICE_MOUSEPAD: i32 = 4;
pub const DEVICE_KEYPAD: i32 = 5;
pub const DEVICE_SYSTEM: i32 = 6;
pub const DEVICE_SPEAKERS: i32 = 7;
pub const DEVICE_CHROMALINK: i32 = 8;

/// A device id from `RzChromaSDKDefines.h`.
#[derive(Clone, Copy, Debug)]
pub struct KnownDevice {
    pub name: &'static str,
    pub id: Guid,
    /// Its `DEVICE_INFO_TYPE::DeviceType`.
    pub device_type: i32,
}

const fn known(name: &'static str, id: &str, device_type: i32) -> KnownDevice {
    KnownDevice { name, id: Guid::parse(id), device_type }
}

/// The device ids games pass to `CreateEffect` and `QueryDevice`.
pub static DEVICES: [KnownDevice; 34] = [
    known("BLACKWIDOW_CHROMA", "2EA1BB63-CA28-428D-9F06-196B88330BBB", DEVICE_KEYBOARD),
    known("BLACKWIDOW_CHROMA_TE", "ED1C1B82-BFBE-418F-B49D-D03F05B149DF", DEVICE_KEYBOARD),
    known("DEATHSTALKER_CHROMA", "18C5AD9B-4326-4828-92C4-2669A66D2283", DEVICE_KEYBOARD),
    known("OVERWATCH_KEYBOARD", "872AB2A9-7959-4478-9FED-15F6186E72E4", DEVICE_KEYBOARD),
    known("BLACKWIDOW_X_CHROMA", "5AF60076-ADE9-43D4-B574-52599293B554", DEVICE_KEYBOARD),
    known("BLACKWIDOW_X_TE_CHROMA", "2D84DD51-3290-4AAC-9A89-D8AFDE38B57C", DEVICE_KEYBOARD),
    known("ORNATA_CHROMA", "803378C1-CC48-4970-8539-D828CC1D420A", DEVICE_KEYBOARD),
    known("BLADE_STEALTH", "C83BDFE8-E7FC-40E0-99DB-872E23F19891", DEVICE_KEYBOARD),
    known("BLADE", "F2BEDFAF-A0FE-4651-9D41-B6CE603A3DDD", DEVICE_KEYBOARD),
    known("BLADE_PRO", "A73AC338-F0E5-4BF7-91AE-DD1F7E1737A5", DEVICE_KEYBOARD),
    known("HUNTSMAN", "F85E7473-8F03-45B6-A16E-CE26CB8D2441", DEVICE_KEYBOARD),
    known("BLACKWIDOW_ELITE", "16BB5ABD-C1CD-4CB3-BDF7-62438748BD98", DEVICE_KEYBOARD),
    known("DEATHADDER_CHROMA", "AEC50D91-B1F1-452F-8E16-7B73F376FDF3", DEVICE_MOUSE),
    known("MAMBA_CHROMA_TE", "7EC00450-E0EE-4289-89D5-0D879C19061A", DEVICE_MOUSE),
    known("DIAMONDBACK_CHROMA", "FF8A5929-4512-4257-8D59-C647BF9935D0", DEVICE_MOUSE),
    known("MAMBA_CHROMA", "D527CBDC-EB0A-483A-9E89-66D50463EC6C", DEVICE_MOUSE),
    known("NAGA_EPIC_CHROMA", "D714C50B-7158-4368-B99C-601ACB985E98", DEVICE_MOUSE),
    known("NAGA_CHROMA", "F1876328-6CA4-46AE-BE04-BE812B414433", DEVICE_MOUSE),
    known("OROCHI_CHROMA", "52C15681-4ECE-4DD9-8A52-A1418459EB34", DEVICE_MOUSE),
    known("NAGA_HEX_CHROMA", "195D70F5-F285-4CFF-99F2-B8C0E9658DB4", DEVICE_MOUSE),
    known("DEATHADDER_ELITE_CHROMA", "77834867-3237-4A9F-AD77-4A46C4183003", DEVICE_MOUSE),
    known("KRAKEN71_CHROMA", "CD1E09A5-D5E6-4A6C-A93B-E6D9BF1D2092", DEVICE_HEADSET),
    known("MANOWAR_CHROMA", "DF3164D7-5408-4A0E-8A7F-A7412F26BEBF", DEVICE_HEADSET),
    known("KRAKEN71_REFRESH_CHROMA", "7FB8A36E-9E74-4BB3-8C86-CAC7F7891EBD", DEVICE_HEADSET),
    known("KRAKEN_KITTY", "FB357780-4617-43A7-960F-D1190ED54806", DEVICE_HEADSET),
    known("FIREFLY_CHROMA", "80F95A94-73D2-48CA-AE9A-0986789A9AF2", DEVICE_MOUSEPAD),
    known("TARTARUS_CHROMA", "00F0545C-E180-4AD1-8E8A-419061CE505E", DEVICE_KEYPAD),
    known("ORBWEAVER_CHROMA", "9D24B0AB-0162-466C-9640-7A924AA4D9FD", DEVICE_KEYPAD),
    // The header's "Chroma Linked devices": PCs, a monitor and the Core and Chroma
    // boxes, here system devices.
    known("LENOVO_Y900", "35F6F18D-1AE5-436C-A575-AB44A127903A", DEVICE_SYSTEM),
    known("LENOVO_Y27", "47DB1FA7-6B9B-4EE6-B6F4-4071A3B2053B", DEVICE_SYSTEM),
    known("CORE_CHROMA", "0201203B-62F3-4C50-83DD-598BABD208E0", DEVICE_SYSTEM),
    known("CHROMABOX", "BB2E9C9B-B0D2-461A-BA52-230B5D6C3609", DEVICE_SYSTEM),
    known("NOMMO_CHROMA", "45B308F2-CD44-4594-8375-4D5945AD880E", DEVICE_SPEAKERS),
    known("NOMMO_CHROMA_PRO", "3017280B-D7F9-4D7B-930E-7B47181B46B5", DEVICE_SPEAKERS),
];

/// The known device with id `id`.
pub fn known_device(id: &Guid) -> Option<&'static KnownDevice> {
    DEVICES.iter().find(|d| d.id == *id)
}

/// The generic effects of `CreateEffect` (`ChromaSDK::EFFECT_TYPE`) and their
/// parameters.
pub mod generic {
    pub const CHROMA_NONE: i32 = 0;
    pub const CHROMA_WAVE: i32 = 1;
    pub const CHROMA_SPECTRUMCYCLING: i32 = 2;
    pub const CHROMA_BREATHING: i32 = 3;
    pub const CHROMA_BLINKING: i32 = 4;
    pub const CHROMA_REACTIVE: i32 = 5;
    pub const CHROMA_STATIC: i32 = 6;
    /// A 30 × 30 grid, `CUSTOM_EFFECT_TYPE`.
    pub const CHROMA_CUSTOM: i32 = 7;
    pub const CHROMA_RESERVED: i32 = 8;

    /// `STATIC_EFFECT_TYPE`: the colour comes after a `size_t` and a `DWORD`, so at
    /// offset 12 in 64-bit programs and 8 in 32-bit ones.
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Static {
        pub size: usize,
        pub param: u32,
        pub color: u32,
    }
}

/// `ChromaSDK::Keyboard`.
pub mod keyboard {
    pub const ROWS: usize = 6;
    pub const COLUMNS: usize = 22;

    pub const CHROMA_NONE: i32 = 0;
    pub const CHROMA_BREATHING: i32 = 1;
    pub const CHROMA_CUSTOM: i32 = 2;
    pub const CHROMA_REACTIVE: i32 = 3;
    pub const CHROMA_STATIC: i32 = 4;
    pub const CHROMA_SPECTRUMCYCLING: i32 = 5;
    pub const CHROMA_WAVE: i32 = 6;
    pub const CHROMA_RESERVED: i32 = 7;
    pub const CHROMA_CUSTOM_KEY: i32 = 8;
    pub const CHROMA_CUSTOM2: i32 = 9;

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Breathing {
        pub kind: i32,
        pub color1: u32,
        pub color2: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Custom {
        pub color: [[u32; COLUMNS]; ROWS],
    }

    /// `CUSTOM_KEY_EFFECT_TYPE`: a key's colour where it carries `0x01000000`.
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct CustomKey {
        pub color: [[u32; COLUMNS]; ROWS],
        pub key: [[u32; COLUMNS]; ROWS],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Static {
        pub color: u32,
    }

    /// `Keyboard::v2`, `CHROMA_CUSTOM2`: the extended 8 × 24 grid.
    pub mod v2 {
        pub const ROWS: usize = 8;
        pub const COLUMNS: usize = 24;

        #[repr(C)]
        #[derive(Clone, Copy)]
        pub struct Custom {
            pub color: [[u32; COLUMNS]; ROWS],
            pub key: [[u32; super::COLUMNS]; super::ROWS],
        }
    }
}

/// `ChromaSDK::Mouse`.
pub mod mouse {
    /// LEDs of the old layout (`RZLED`, `CHROMA_CUSTOM`).
    pub const LEDS: usize = 30;
    pub const ROWS: usize = 9;
    pub const COLUMNS: usize = 7;

    pub const CHROMA_NONE: i32 = 0;
    pub const CHROMA_BLINKING: i32 = 1;
    pub const CHROMA_BREATHING: i32 = 2;
    pub const CHROMA_CUSTOM: i32 = 3;
    pub const CHROMA_REACTIVE: i32 = 4;
    pub const CHROMA_SPECTRUMCYCLING: i32 = 5;
    pub const CHROMA_STATIC: i32 = 6;
    pub const CHROMA_WAVE: i32 = 7;
    pub const CHROMA_CUSTOM2: i32 = 8;

    /// `STATIC_EFFECT_TYPE` (and `BLINKING_EFFECT_TYPE`, the same layout).
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Static {
        pub led: i32,
        pub color: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Breathing {
        pub led: i32,
        pub kind: i32,
        pub color1: u32,
        pub color2: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Custom {
        pub color: [u32; LEDS],
    }

    /// `CUSTOM_EFFECT_TYPE2`.
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Custom2 {
        pub color: [[u32; COLUMNS]; ROWS],
    }
}

/// `ChromaSDK::Headset`.
pub mod headset {
    pub const LEDS: usize = 5;

    pub const CHROMA_NONE: i32 = 0;
    pub const CHROMA_STATIC: i32 = 1;
    pub const CHROMA_BREATHING: i32 = 2;
    pub const CHROMA_SPECTRUMCYCLING: i32 = 3;
    pub const CHROMA_CUSTOM: i32 = 4;

    /// `STATIC_EFFECT_TYPE` (and `BREATHING_EFFECT_TYPE`, the same layout).
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Static {
        pub color: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Custom {
        pub color: [u32; LEDS],
    }
}

/// `ChromaSDK::Mousepad`.
pub mod mousepad {
    pub const LEDS: usize = 15;
    /// LEDs of `CHROMA_CUSTOM2` (`Mousepad::v2`).
    pub const LEDS2: usize = 20;

    pub const CHROMA_NONE: i32 = 0;
    pub const CHROMA_BREATHING: i32 = 1;
    pub const CHROMA_CUSTOM: i32 = 2;
    pub const CHROMA_SPECTRUMCYCLING: i32 = 3;
    pub const CHROMA_STATIC: i32 = 4;
    pub const CHROMA_WAVE: i32 = 5;
    pub const CHROMA_CUSTOM2: i32 = 6;

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Breathing {
        pub kind: i32,
        pub color1: u32,
        pub color2: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Custom {
        pub color: [u32; LEDS],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Custom2 {
        pub color: [u32; LEDS2],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Static {
        pub color: u32,
    }
}

/// `ChromaSDK::Keypad`.
pub mod keypad {
    pub const ROWS: usize = 4;
    pub const COLUMNS: usize = 5;

    pub const CHROMA_NONE: i32 = 0;
    pub const CHROMA_BREATHING: i32 = 1;
    pub const CHROMA_CUSTOM: i32 = 2;
    pub const CHROMA_REACTIVE: i32 = 3;
    pub const CHROMA_SPECTRUMCYCLING: i32 = 4;
    pub const CHROMA_STATIC: i32 = 5;
    pub const CHROMA_WAVE: i32 = 6;

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Breathing {
        pub kind: i32,
        pub color1: u32,
        pub color2: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Custom {
        pub color: [[u32; COLUMNS]; ROWS],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Static {
        pub color: u32,
    }
}

/// `ChromaSDK::ChromaLink`.
pub mod chroma_link {
    pub const LEDS: usize = 5;

    pub const CHROMA_NONE: i32 = 0;
    pub const CHROMA_CUSTOM: i32 = 1;
    pub const CHROMA_STATIC: i32 = 2;

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Custom {
        pub color: [u32; LEDS],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Static {
        pub color: u32,
    }
}
