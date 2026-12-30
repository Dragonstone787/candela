//! The products Candela has drawings of: catalogue ids, names and vendors.
//!
//! Ids are `vendor.product` (`"corsair.dominator_titanium"`) for whole devices and
//! for components (`"lianli.sl_inf_120"`, one fan on a hub). They appear in
//! `DeviceInfo.product`, `ZoneInfo.product` and drawings. Names are the
//! manufacturer's product names, used as labels only; drawings carry no logos.

/// One catalogue entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CatalogEntry {
    pub id: &'static str,
    pub name: &'static str,
    pub vendor: &'static str,
    /// A component of other products (one fan, one pump head), not a device.
    pub component: bool,
}

const fn device(id: &'static str, vendor: &'static str, name: &'static str) -> CatalogEntry {
    CatalogEntry {
        id,
        name,
        vendor,
        component: false,
    }
}

const fn component(id: &'static str, vendor: &'static str, name: &'static str) -> CatalogEntry {
    CatalogEntry {
        id,
        name,
        vendor,
        component: true,
    }
}

pub const UNI_HUB_SL_INF: &str = "lianli.uni_hub_sl_inf";
pub const SL_INF_120: &str = "lianli.sl_inf_120";
pub const SL_INF_WIRELESS_120: &str = "lianli.sl_inf_wireless_120";
pub const GALAHAD2_LCD: &str = "lianli.galahad2_lcd";
pub const GALAHAD2_LCD_PUMP: &str = "lianli.galahad2_lcd.pump";
pub const GALAHAD2_FAN_120: &str = "lianli.galahad2_fan_120";
pub const GALAHAD2_FAN_140: &str = "lianli.galahad2_fan_140";
pub const LS100: &str = "corsair.ls100";
pub const LT100: &str = "corsair.lt100";
/// The older controllers with LED channels, drawn from the devices set up on them.
pub const COMMANDER_PRO: &str = "corsair.commander_pro";
pub const LIGHTING_NODE_PRO: &str = "corsair.lighting_node_pro";
pub const LIGHTING_NODE_CORE: &str = "corsair.lighting_node_core";
/// The COMMANDER CORE family, drawn from what is plugged into its ports.
pub const COMMANDER_CORE: &str = "corsair.commander_core";
pub const COMMANDER_CORE_XT: &str = "corsair.commander_core_xt";
pub const COMMANDER_DUO: &str = "corsair.commander_duo";
/// A Corsair iCUE LINK System Hub with the devices on its chains.
pub const ICUE_LINK_HUB: &str = "corsair.icue_link_hub";
pub const DOMINATOR_TITANIUM: &str = "corsair.dominator_titanium";
/// Every Corsair DDR5 stick of a board as one device.
pub const MEMORY: &str = "corsair.ddr5_memory";
pub const DOMINATOR_TITANIUM_BAR: &str = "corsair.dominator_titanium.light_bar";
pub const X870E_EXTREME: &str = "asus.rog_crosshair_x870e_extreme";
pub const ASTRAL_5090: &str = "asus.rog_astral_rtx5090";
pub const TUF_RX7900XTX: &str = "asus.tuf_rx7900xtx";
pub const HARPE2_EE20: &str = "asus.rog_harpe2_ee20";
pub const HARPE2_ACE: &str = "asus.rog_harpe2_ace";
pub const Q6_HE_8K: &str = "keychron.q6_he_8k";
/// One ARGB output's chain of LEDs, wherever they are (a header, a fan channel).
pub const ARGB_CHAIN: &str = "generic.argb_chain";

/// Every product and component with a drawing.
pub const CATALOG: &[CatalogEntry] = &[
    device(UNI_HUB_SL_INF, "Lian Li", "UNI HUB SL-INF"),
    component(SL_INF_120, "Lian Li", "UNI FAN SL-INF 120"),
    component(SL_INF_WIRELESS_120, "Lian Li", "UNI FAN SL-INF 120 Wireless"),
    device(GALAHAD2_LCD, "Lian Li", "Galahad II LCD"),
    component(GALAHAD2_LCD_PUMP, "Lian Li", "Galahad II LCD pump head"),
    component(GALAHAD2_FAN_120, "Lian Li", "Galahad II LCD fan (120 mm)"),
    component(GALAHAD2_FAN_140, "Lian Li", "Galahad II LCD fan (140 mm)"),
    device(LS100, "Corsair", "iCUE LS100 Smart Lighting Strips"),
    device(LT100, "Corsair", "iCUE LT100 Smart Lighting Towers"),
    device(COMMANDER_PRO, "Corsair", "Commander PRO"),
    device(LIGHTING_NODE_PRO, "Corsair", "Lighting Node PRO"),
    device(LIGHTING_NODE_CORE, "Corsair", "Lighting Node CORE"),
    device(COMMANDER_CORE, "Corsair", "iCUE COMMANDER CORE"),
    device(COMMANDER_CORE_XT, "Corsair", "iCUE COMMANDER CORE XT"),
    device(COMMANDER_DUO, "Corsair", "iCUE COMMANDER DUO"),
    device(ICUE_LINK_HUB, "Corsair", "iCUE LINK System Hub"),
    device(DOMINATOR_TITANIUM, "Corsair", "Dominator Titanium DDR5"),
    device(MEMORY, "Corsair", "DDR5 memory"),
    component(DOMINATOR_TITANIUM_BAR, "Corsair", "Dominator Titanium light bar"),
    device(X870E_EXTREME, "ASUS", "ROG Crosshair X870E Extreme"),
    device("asus.rog_crosshair_x870e_glacial", "ASUS", "ROG Crosshair X870E Glacial"),
    device("asus.rog_crosshair_x870e_hero", "ASUS", "ROG Crosshair X870E Hero"),
    device("asus.rog_crosshair_x870e_dark_hero", "ASUS", "ROG Crosshair X870E Dark Hero"),
    device("asus.rog_crosshair_x870e_apex", "ASUS", "ROG Crosshair X870E Apex"),
    device("asus.rog_crosshair_x670e_extreme", "ASUS", "ROG Crosshair X670E Extreme"),
    device("asus.rog_crosshair_x670e_hero", "ASUS", "ROG Crosshair X670E Hero"),
    device("asus.rog_crosshair_x670e_gene", "ASUS", "ROG Crosshair X670E Gene"),
    device("asus.rog_strix_x870e_e", "ASUS", "ROG Strix X870E-E Gaming"),
    device("asus.rog_strix_x870e_a", "ASUS", "ROG Strix X870E-A Gaming"),
    device("asus.rog_strix_x870e_h", "ASUS", "ROG Strix X870E-H Gaming"),
    device("asus.rog_strix_x870_f", "ASUS", "ROG Strix X870-F Gaming"),
    device("asus.rog_strix_x870_a", "ASUS", "ROG Strix X870-A Gaming"),
    device("asus.rog_strix_x870_i", "ASUS", "ROG Strix X870-I Gaming"),
    device("asus.rog_strix_x670e_e", "ASUS", "ROG Strix X670E-E Gaming"),
    device("asus.rog_strix_x670e_f", "ASUS", "ROG Strix X670E-F Gaming"),
    device("asus.rog_strix_x670e_a", "ASUS", "ROG Strix X670E-A Gaming"),
    device("asus.rog_strix_x670e_i", "ASUS", "ROG Strix X670E-I Gaming"),
    device("asus.tuf_gaming_x870e_plus", "ASUS", "TUF Gaming X870E-Plus"),
    device("asus.tuf_gaming_x870_plus", "ASUS", "TUF Gaming X870-Plus"),
    device("asus.tuf_gaming_x870_pro", "ASUS", "TUF Gaming X870-Pro"),
    device("asus.tuf_gaming_x670e_plus", "ASUS", "TUF Gaming X670E-Plus"),
    device("asus.prime_x870_p", "ASUS", "Prime X870-P"),
    device("asus.prime_x670e_pro", "ASUS", "Prime X670E-Pro"),
    device("asus.prime_x670_p", "ASUS", "Prime X670-P"),
    device("asus.proart_x870e_creator", "ASUS", "ProArt X870E-Creator"),
    device("asus.proart_x670e_creator", "ASUS", "ProArt X670E-Creator"),
    device(ASTRAL_5090, "ASUS", "ROG Astral GeForce RTX 5090"),
    device(TUF_RX7900XTX, "ASUS", "TUF Gaming Radeon RX 7900 XTX"),
    device(HARPE2_EE20, "ASUS", "ROG Harpe II Extreme Edition 20"),
    device(HARPE2_ACE, "ASUS", "ROG Harpe II Ace"),
    device(Q6_HE_8K, "Keychron", "Q6 HE 8K"),
    component(ARGB_CHAIN, "", "ARGB chain"),
];

/// The catalogue entry for `id`.
pub fn find(id: &str) -> Option<&'static CatalogEntry> {
    CATALOG.iter().find(|e| e.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_dotted() {
        for (i, e) in CATALOG.iter().enumerate() {
            assert!(e.id.contains('.'), "{}", e.id);
            assert!(CATALOG[..i].iter().all(|o| o.id != e.id), "duplicate {}", e.id);
            assert!(!e.name.is_empty());
        }
        assert_eq!(find(LS100).unwrap().vendor, "Corsair");
        assert!(find(SL_INF_120).unwrap().component);
        assert!(find("nope.nothing").is_none());
    }
}
