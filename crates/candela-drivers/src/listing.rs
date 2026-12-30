//! What Candela does with each model of a driver's table, for the lists of supported
//! devices (the service's `GET /api/modules` and `GET /api/supported`, and the
//! guide's list written from them).
//!
//! A driver's descriptor says what the driver controls ([`Descriptor::controls`]);
//! some drivers treat their models apart: they only read one, light another only,
//! or refuse one. Those answer here from their own tables and flags, the same ones
//! their `open` goes by, so a model switched off there can't stay in the lists with
//! what it no longer gets.
//!
//! [`Descriptor::controls`]: crate::Descriptor::controls

use crate::{
    Control, SupportedDevice, asetek, astro, asus_ryujin, bequiet_io, corsair_axi, corsair_lighting_node, hyte_nexus,
    lianli_flex_usb, logitech_hidpp, msi_coreliquid, msi_mystic_light, nzxt, thermaltake,
};

/// What Candela does with one model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Driven {
    /// What its driver's descriptor says.
    All,
    /// Only these: a model that is only read, lit only, or without a pump. A model
    /// that is only read gets [`Control::Readings`] for the speeds it reads, also where
    /// its driver's descriptor sets them on the others.
    Only(&'static [Control]),
    /// Nothing: refused, switched off or never opened.
    Not,
}

/// What a model that is only read gets: its temperatures and the speeds of its fans
/// and pump.
pub const READ_ONLY: Driven = Driven::Only(&[Control::Temperatures, Control::Readings]);

/// The models behind one entry of the drivers' tables ([`crate::supported_devices`]),
/// as the lists of supported devices name them, each with what Candela does with it.
/// An entry may stand for two models that get different things (MSI's K360 and
/// K240): then each is named on its own.
pub fn listed(entry: &'static SupportedDevice) -> Vec<(&'static str, Driven)> {
    if entry.driver == msi_coreliquid::DRIVER {
        return msi_coreliquid::listed(entry);
    }
    vec![(entry.name, driven(entry))]
}

/// What Candela does with the model of `entry`, by its driver's own table.
fn driven(entry: &SupportedDevice) -> Driven {
    let Some(pid) = entry.pid else {
        return Driven::All;
    };
    match entry.driver {
        asetek::DRIVER => asetek::driven(pid),
        astro::DRIVER => astro::driven(pid),
        asus_ryujin::DRIVER => asus_ryujin::driven(pid),
        bequiet_io::DRIVER => bequiet_io::driven(pid),
        corsair_axi::DRIVER => corsair_axi::driven(pid),
        corsair_lighting_node::DRIVER => corsair_lighting_node::driven(pid),
        hyte_nexus::DRIVER => hyte_nexus::driven(pid),
        lianli_flex_usb::DRIVER => lianli_flex_usb::driven(pid),
        logitech_hidpp::DRIVER => logitech_hidpp::driven(pid),
        msi_mystic_light::DRIVER => msi_mystic_light::driven(entry),
        nzxt::DRIVER => nzxt::driven(pid),
        thermaltake::DRIVER => thermaltake::driven(pid),
        _ => Driven::All,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DRIVERS, supported_devices};

    /// What a model gets is never more than its driver controls: only the speeds a
    /// model that is only read gets may be beyond it.
    #[test]
    fn a_model_gets_no_more_than_its_driver_controls() {
        for entry in supported_devices() {
            let d = DRIVERS.iter().find(|d| d.id == entry.driver).unwrap();
            for (name, driven) in listed(entry) {
                if let Driven::Only(controls) = driven {
                    assert!(!controls.is_empty(), "{} {name}: Driven::Not, not an empty list", d.id);
                    for &c in controls {
                        assert!(d.has(c) || c == Control::Readings, "{} {name}: {c:?}", d.id);
                    }
                    assert!(controls.len() < d.controls.len() || controls.iter().any(|c| !d.has(*c)), "{} {name}: that is All", d.id);
                }
            }
        }
    }

    /// An entry is named as it is, but where it stands for two models.
    #[test]
    fn an_entry_keeps_its_name_but_where_it_stands_for_two_models() {
        for entry in supported_devices() {
            let names: Vec<&str> = listed(entry).into_iter().map(|(n, _)| n).collect();
            if entry.driver != msi_coreliquid::DRIVER {
                assert_eq!(names, [entry.name], "{}", entry.driver);
            }
            assert!(!names.is_empty() && names.iter().all(|n| !n.contains(" and ") || entry.driver != msi_coreliquid::DRIVER), "{names:?}");
        }
    }
}
