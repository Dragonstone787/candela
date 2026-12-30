//! Telling an integrated GPU (the Radeon of a Ryzen processor, an Intel UHD or
//! Iris) from a graphics card by its name, so the GPU signals come from the card
//! and the two get names that can't be mixed up. Windows' GPU counters and ADL
//! name an AMD processor's GPU just "AMD Radeon(TM) Graphics"; Candela calls it
//! "AMD Radeon(TM) Graphics (integrated)" in both, so the two sources' readings
//! of it stay one piece of hardware.

/// What Candela adds to an integrated GPU's name.
const SUFFIX: &str = " (integrated)";

/// Whether a GPU's name is an integrated GPU's: an AMD one named "... Graphics"
/// without an RX model ("AMD Radeon(TM) Graphics", "AMD Radeon 780M Graphics",
/// "AMD Radeon(TM) Vega 8 Graphics"), or an Intel UHD, Iris, HD Graphics or plain
/// "Intel(R) Graphics" / "Intel(R) Arc(TM) Graphics" (Core Ultra's, while the Arc
/// cards have a model: "Intel(R) Arc(TM) A770 Graphics").
pub fn looks_integrated(name: &str) -> bool {
    let n = name
        .to_ascii_lowercase()
        .replace("(tm)", "")
        .replace("(r)", "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let n = n.strip_suffix(SUFFIX.trim_start()).map_or(n.as_str(), str::trim_end);
    if n.contains("radeon") {
        return n.ends_with("graphics") && !n.contains(" rx ") && !n.contains(" pro ");
    }
    if n.contains("intel") {
        return n.contains("uhd")
            || n.contains("iris")
            || n.contains("hd graphics")
            || n == "intel graphics"
            || n == "intel arc graphics";
    }
    false
}

/// The name Candela shows for a GPU: integrated ones say so.
pub(crate) fn display_name(name: &str) -> String {
    let name = name.trim();
    if looks_integrated(name) && !name.ends_with(SUFFIX) {
        format!("{name}{SUFFIX}")
    } else {
        name.to_string()
    }
}

/// The GPU name in a HWiNFO sensor group's name (`GPU [#1]: AMD Radeon(TM)
/// Graphics: ...`) with its number: `(1, "AMD Radeon(TM) Graphics")`.
pub(crate) fn hwinfo_gpu(hardware: &str) -> Option<(u32, &str)> {
    let rest = hardware.strip_prefix("GPU [#")?;
    let (n, rest) = rest.split_once(']')?;
    let name = rest.trim_start_matches(':').trim();
    let name = name.split(": ").next().unwrap_or(name).trim();
    Some((n.parse().ok()?, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integrated_gpus_by_name() {
        for name in [
            "AMD Radeon(TM) Graphics",
            "AMD Radeon Graphics",
            "AMD Radeon 780M Graphics",
            "AMD Radeon(TM) Vega 8 Graphics",
            "AMD Radeon(TM) Graphics (integrated)",
            "Intel(R) UHD Graphics 770",
            "Intel(R) Iris(R) Xe Graphics",
            "Intel(R) HD Graphics 630",
            "Intel(R) Graphics",
            "Intel(R) Arc(TM) Graphics",
        ] {
            assert!(looks_integrated(name), "{name}");
        }
        for name in [
            "AMD Radeon RX 7900 XTX",
            "AMD Radeon RX 9070 XT",
            "AMD Radeon PRO W7900",
            "AMD Radeon RX Vega 64 Graphics",
            "Radeon RX 580 Series",
            "Intel(R) Arc(TM) A770 Graphics",
            "Intel(R) Arc(TM) B580 Graphics",
            "NVIDIA GeForce RTX 5090",
            "",
        ] {
            assert!(!looks_integrated(name), "{name}");
        }
    }

    #[test]
    fn integrated_gpus_say_so_once() {
        assert_eq!(display_name("AMD Radeon(TM) Graphics"), "AMD Radeon(TM) Graphics (integrated)");
        assert_eq!(
            display_name("AMD Radeon(TM) Graphics (integrated)"),
            "AMD Radeon(TM) Graphics (integrated)"
        );
        assert_eq!(display_name(" AMD Radeon RX 7900 XTX "), "AMD Radeon RX 7900 XTX");
    }

    #[test]
    fn hwinfo_gpu_groups() {
        assert_eq!(hwinfo_gpu("GPU [#0]: AMD Radeon RX 7900 XTX"), Some((0, "AMD Radeon RX 7900 XTX")));
        assert_eq!(
            hwinfo_gpu("GPU [#1]: AMD Radeon(TM) Graphics: Enhanced"),
            Some((1, "AMD Radeon(TM) Graphics"))
        );
        assert_eq!(hwinfo_gpu("CPU [#0]: AMD Ryzen 9 7950X"), None);
        assert_eq!(hwinfo_gpu("GPU [#x]: y"), None);
    }
}
