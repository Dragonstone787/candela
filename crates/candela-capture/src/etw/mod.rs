//! Windows' own USB tracing (Event Tracing for Windows): live capture with
//! nothing to install. Windows' USB 3 driver stack, which also drives USB 2 and
//! USB 1 devices plugged into a USB 3 (xHCI) controller, logs every transfer with
//! up to 4 KB of its data when a trace session asks for it. Candela starts such a
//! session in its own process while a capture runs:
//!
//! | provider | keywords | what Candela reads |
//! |---|---|---|
//! | Microsoft-Windows-USB-UCX | Default, Rundown, PartialDataBusTrace, FullDataBusTrace | the controllers, devices and endpoints with their handles; every transfer: its URB (setup packet, flags, lengths, status) and data |
//! | Microsoft-Windows-USB-USBHUB3 | Default, Rundown | each device's ids, descriptors, port path and controller |
//!
//! Both data keywords are asked for: Microsoft's own recipe for a USB trace
//! enables PartialDataBusTrace, and a capture made with FullDataBusTrace alone
//! (0.1.19-beta.1) came without any data. With both, one transfer can come as up
//! to three events (without data, with part of it, with up to 4 KB); the tracker
//! makes them one.
//!
//! Transfers name their device only by a handle, so the hub's device information
//! (ids, port path, the controller's PCI location) is joined with UCX's (handle,
//! port path, controller) to find the selected devices' handles ([`track`]).
//! Every other device's transfers (keyboards and mice included) are dropped in the
//! event callback, by handle, before anything else of them is read, and only
//! counted. What is kept goes through the capture's usual privacy filter.
//!
//! Starting a session needs administrator rights. The session has a fixed name, so
//! one that a crashed Candela left behind is stopped before a new one starts.
//! Event layouts come from Windows itself (TDH reads them from the drivers'
//! manifests); [`schema::builtin`] holds Windows 11 25H2's for when it can't.
//! Sources: Microsoft's "USB Event Tracing for Windows" pages and the drivers'
//! own manifests (docs/research/usb-etw-capture.md).

pub mod diagnose;
pub mod schema;
pub mod track;
#[cfg(windows)]
pub mod trace;

/// The capture's session.
pub const SESSION: &str = "Candela-USB-Capture";
/// `candela probe capture`'s session: its own, so a probe never stops a capture
/// the service is making.
pub const PROBE_SESSION: &str = "Candela-USB-Probe";

/// Microsoft-Windows-USB-UCX: the USB host controller extension.
pub const UCX: u128 = 0x36DA592D_E43A_4E28_AF6F_4BC57C5A11E8;
/// Microsoft-Windows-USB-USBHUB3: the USB 3 hub driver.
pub const HUB3: u128 = 0xAC52AD17_CC01_4F85_8DF5_4DCE4333C99B;

/// The USB 3 stack's keywords (the same in UCX, USBHUB3 and USBXHCI).
pub mod keyword {
    pub const DEFAULT: u64 = 0x1;
    pub const HEADERS_BUS_TRACE: u64 = 0x40;
    pub const PARTIAL_DATA_BUS_TRACE: u64 = 0x80;
    pub const FULL_DATA_BUS_TRACE: u64 = 0x100;
    pub const RUNDOWN: u64 = 0x8000;

    /// Their names, for the diagnosis.
    pub fn names(k: u64) -> Vec<&'static str> {
        [
            (DEFAULT, "Default"),
            (HEADERS_BUS_TRACE, "HeadersBusTrace"),
            (PARTIAL_DATA_BUS_TRACE, "PartialDataBusTrace"),
            (FULL_DATA_BUS_TRACE, "FullDataBusTrace"),
            (RUNDOWN, "Rundown"),
        ]
        .into_iter()
        .filter(|(bit, _)| k & bit != 0)
        .map(|(_, n)| n)
        .collect()
    }
}

/// UCX's events.
pub mod ucx {
    use super::schema::{Tail, Urb};

    pub const RUNDOWN_START: u16 = 1;
    pub const RUNDOWN_STOP: u16 = 2;
    pub const CONTROLLER_RUNDOWN: u16 = 3;
    pub const DEVICE_RUNDOWN: u16 = 5;
    pub const ENDPOINT_RUNDOWN: u16 = 6;
    pub const CONTROLLER_CREATE: u16 = 8;
    pub const CONTROLLER_DELETE: u16 = 9;
    pub const DEVICE_CREATE: u16 = 14;
    pub const DEVICE_DELETE: u16 = 15;
    pub const ENDPOINT_CREATE: u16 = 16;
    pub const ENDPOINT_DELETE: u16 = 17;
    /// `URB_FUNCTION_CONTROL_TRANSFER`: dispatched, completed, completed with data.
    pub const CONTROL_START: u16 = 20;
    pub const CONTROL_STOP: u16 = 21;
    pub const CONTROL_STOP_DATA: u16 = 22;
    /// `URB_FUNCTION_CONTROL_TRANSFER_EX`.
    pub const CONTROL_EX_START: u16 = 23;
    pub const CONTROL_EX_STOP: u16 = 24;
    pub const CONTROL_EX_STOP_DATA: u16 = 25;
    /// `URB_FUNCTION_BULK_OR_INTERRUPT_TRANSFER`; 28 carries part of the data
    /// (PartialDataBusTrace), 29 up to 4 KB (FullDataBusTrace).
    pub const BULK_START: u16 = 26;
    pub const BULK_STOP: u16 = 27;
    pub const BULK_STOP_PARTIAL: u16 = 28;
    pub const BULK_STOP_DATA: u16 = 29;
    /// The completions that carry the transfer's data (the others never do).
    pub const WITH_DATA: [u16; 4] = [
        CONTROL_STOP_DATA,
        CONTROL_EX_STOP_DATA,
        BULK_STOP_PARTIAL,
        BULK_STOP_DATA,
    ];
    /// The older control requests (`URB_FUNCTION_GET_DESCRIPTOR_FROM_DEVICE` …
    /// `URB_FUNCTION_GET_MS_FEATURE_DESCRIPTOR`, `URB_FUNCTION_CLASS_INTERFACE` is 53):
    /// only dispatched; they complete as control transfers.
    pub const LEGACY_FIRST: u16 = 34;
    pub const LEGACY_LAST: u16 = 62;

    /// The URB and what follows it in a transfer event, if `id` is one.
    pub fn transfer_layout(id: u16) -> Option<(Urb, Tail)> {
        Some(match id {
            CONTROL_START => (Urb::Control, Tail::Start),
            CONTROL_STOP => (Urb::Control, Tail::Stop),
            CONTROL_STOP_DATA => (Urb::Control, Tail::StopWithData),
            CONTROL_EX_START => (Urb::ControlEx, Tail::Start),
            CONTROL_EX_STOP => (Urb::ControlEx, Tail::Stop),
            CONTROL_EX_STOP_DATA => (Urb::ControlEx, Tail::StopWithData),
            BULK_START => (Urb::BulkOrInterrupt, Tail::Start),
            BULK_STOP => (Urb::BulkOrInterrupt, Tail::Stop),
            BULK_STOP_PARTIAL | BULK_STOP_DATA => (Urb::BulkOrInterrupt, Tail::StopWithData),
            LEGACY_FIRST..=LEGACY_LAST => (Urb::Control, Tail::Start),
            _ => return None,
        })
    }

    /// What an event is, for the diagnosis.
    pub fn name(id: u16) -> &'static str {
        match id {
            RUNDOWN_START => "rundown start",
            RUNDOWN_STOP => "rundown end",
            CONTROLLER_RUNDOWN => "controller (rundown)",
            4 => "root hub (rundown)",
            DEVICE_RUNDOWN => "device (rundown)",
            ENDPOINT_RUNDOWN => "endpoint (rundown)",
            CONTROLLER_CREATE => "controller added",
            CONTROLLER_DELETE => "controller removed",
            DEVICE_CREATE => "device added",
            DEVICE_DELETE => "device removed",
            ENDPOINT_CREATE => "endpoint added",
            ENDPOINT_DELETE => "endpoint removed",
            CONTROL_START => "control transfer sent",
            CONTROL_STOP => "control transfer done",
            CONTROL_STOP_DATA => "control transfer done, with data",
            CONTROL_EX_START => "control transfer (ex) sent",
            CONTROL_EX_STOP => "control transfer (ex) done",
            CONTROL_EX_STOP_DATA => "control transfer (ex) done, with data",
            BULK_START => "bulk/interrupt transfer sent",
            BULK_STOP => "bulk/interrupt transfer done",
            BULK_STOP_PARTIAL => "bulk/interrupt transfer done, part of the data",
            BULK_STOP_DATA => "bulk/interrupt transfer done, with data",
            30..=33 => "isochronous transfer",
            LEGACY_FIRST..=LEGACY_LAST => "control request sent",
            _ => "other",
        }
    }
}

/// USBHUB3's events.
pub mod hub3 {
    pub const RUNDOWN_START: u16 = 1;
    pub const RUNDOWN_STOP: u16 = 2;
    /// A connected device, at the start of the session.
    pub const DEVICE_RUNDOWN: u16 = 6;
    /// A device that has just been plugged in and enumerated.
    pub const DEVICE_READY: u16 = 43;

    pub fn name(id: u16) -> &'static str {
        match id {
            RUNDOWN_START => "rundown start",
            RUNDOWN_STOP => "rundown end",
            DEVICE_RUNDOWN => "device information (rundown)",
            DEVICE_READY => "device information (plugged in)",
            _ => "other",
        }
    }
}

/// A provider the session enables.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Provider {
    pub guid: u128,
    pub name: &'static str,
    /// Enabled with these while the session looks at what is connected.
    pub first: u64,
    /// Then with these, once the selected devices were found.
    pub then: u64,
}

pub const PROVIDERS: [Provider; 2] = [
    Provider {
        guid: UCX,
        name: "Microsoft-Windows-USB-UCX",
        first: keyword::DEFAULT | keyword::RUNDOWN,
        then: keyword::DEFAULT
            | keyword::RUNDOWN
            | keyword::PARTIAL_DATA_BUS_TRACE
            | keyword::FULL_DATA_BUS_TRACE,
    },
    Provider {
        guid: HUB3,
        name: "Microsoft-Windows-USB-USBHUB3",
        first: keyword::DEFAULT | keyword::RUNDOWN,
        then: keyword::DEFAULT | keyword::RUNDOWN,
    },
];

impl Provider {
    /// How it was enabled, for a capture's summary of the tracing: `then` is the
    /// keywords it ended up with, `error` why Windows refused them.
    pub fn summary(&self, then: u64, error: Option<String>) -> crate::format::EtwProvider {
        crate::format::EtwProvider {
            name: self.name.into(),
            keywords_first: format!("{:#x}", self.first),
            keywords: format!("{then:#x}"),
            keyword_names: keyword::names(then).into_iter().map(str::to_string).collect(),
            error,
        }
    }
}

/// Windows' own descriptions (TDH) of the events that carry a transfer's data,
/// as they came: for the capture's summary and the probe.
pub fn data_layouts(cache: &schema::Cache) -> Vec<crate::format::EtwLayout> {
    cache
        .tdh_layouts(|p, id| p == UCX && ucx::WITH_DATA.contains(&id))
        .into_iter()
        .map(|((p, id, version), s)| crate::format::EtwLayout {
            provider: provider_name(p).into(),
            id,
            version,
            fields: s.describe(),
        })
        .collect()
}

/// The provider's name, for the diagnosis.
pub fn provider_name(guid: u128) -> &'static str {
    PROVIDERS
        .iter()
        .find(|p| p.guid == guid)
        .map_or("other", |p| p.name)
}

/// What an event is, for the diagnosis.
pub fn event_name(provider: u128, id: u16) -> &'static str {
    match provider {
        UCX => ucx::name(id),
        HUB3 => hub3::name(id),
        _ => "other",
    }
}

/// A Windows timestamp (100 ns since 1601) as microseconds since the Unix epoch.
pub fn filetime_us(t: i64) -> i64 {
    (t - 116_444_736_000_000_000) / 10
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn providers_and_keywords_are_windows_own() {
        // GUIDs as the drivers' manifests give them.
        assert_eq!(format!("{UCX:032X}"), "36DA592DE43A4E28AF6F4BC57C5A11E8");
        assert_eq!(format!("{HUB3:032X}"), "AC52AD17CC014F858DF54DCE4333C99B");
        // Default, Rundown, PartialDataBusTrace and FullDataBusTrace: Microsoft's
        // recipe asks for PartialDataBusTrace; FullDataBusTrace gives up to 4 KB.
        assert_eq!(PROVIDERS[0].then, 0x8181);
        assert_eq!(
            keyword::names(0x8181),
            ["Default", "PartialDataBusTrace", "FullDataBusTrace", "Rundown"]
        );
        assert_eq!(PROVIDERS[0].then & keyword::HEADERS_BUS_TRACE, 0, "never headers only");
        assert_eq!(PROVIDERS[1].then, 0x8001);
        for p in PROVIDERS {
            assert_eq!(p.first & p.then, p.first, "{}", p.name);
            assert_eq!(provider_name(p.guid), p.name);
        }
        assert_eq!(provider_name(1), "other");
        let s = PROVIDERS[0].summary(0x8181, None);
        assert_eq!((s.keywords_first.as_str(), s.keywords.as_str()), ("0x8001", "0x8181"));
        assert_eq!(s.keyword_names.len(), 4);
        let refused = PROVIDERS[1].summary(0x8001, Some("access denied".into()));
        assert_eq!(refused.error.as_deref(), Some("access denied"));
    }

    #[test]
    fn transfer_events_are_told_apart() {
        use schema::{Tail, Urb};
        assert_eq!(ucx::transfer_layout(22), Some((Urb::Control, Tail::StopWithData)));
        assert_eq!(ucx::transfer_layout(53), Some((Urb::Control, Tail::Start)));
        assert_eq!(ucx::transfer_layout(29), Some((Urb::BulkOrInterrupt, Tail::StopWithData)));
        assert_eq!(ucx::transfer_layout(24), Some((Urb::ControlEx, Tail::Stop)));
        assert_eq!(ucx::transfer_layout(30), None);
        assert_eq!(ucx::transfer_layout(5), None);
        assert_eq!(event_name(UCX, 53), "control request sent");
        assert_eq!(event_name(HUB3, 43), "device information (plugged in)");
        assert_eq!(event_name(7, 1), "other");
        // The events that carry data are exactly the completions with a data tail,
        // and the capture file's list of completions has every completion.
        let with_data: Vec<u16> = (0..=255)
            .filter(|&id| matches!(ucx::transfer_layout(id), Some((_, Tail::StopWithData))))
            .collect();
        assert_eq!(with_data, ucx::WITH_DATA);
        let completions: Vec<u16> = (0..=255)
            .filter(|&id| {
                matches!(ucx::transfer_layout(id), Some((_, Tail::Stop | Tail::StopWithData)))
            })
            .collect();
        assert_eq!(completions, crate::format::ETW_COMPLETIONS);
    }

    #[test]
    fn windows_timestamps_become_unix_microseconds() {
        // 2026-01-01T00:00:00Z.
        assert_eq!(filetime_us(134_116_992_000_000_000), 1_767_225_600_000_000);
        assert_eq!(filetime_us(116_444_736_000_000_000), 0);
    }
}
