//! Lighting in the colours of the song playing: a layer with its switch on
//! ([`LayerSpec::album`]) draws its effect in the colours the service found on the
//! song's cover ([`Engine::set_album`]), the one there is most of first. Without a
//! song (or its cover) the layer draws as it would without the switch.
//!
//! The website's thumbnails do the same (`web/js/lib/accent.js`);
//! `web/test/fixtures/album-effects.json` holds both to it.
//!
//! [`Engine::set_album`]: crate::Engine::set_album

use crate::accent::{DARK, put_accent, takes_accent};
use crate::color::Rgb;
use crate::effects::EffectSpec;
use crate::palette::{GradientStop, PaletteSpec};
use crate::scene::{LayerSpec, SceneSpec};

/// `colours` evenly round a palette, back to the first at its end: for effects that go
/// round and round it.
fn round(colours: &[Rgb]) -> PaletteSpec {
    let n = colours.len();
    let at = |i: usize| GradientStop { pos: i as f32 / n as f32, color: colours[i % n] };
    PaletteSpec::Stops((0..=n).map(at).collect())
}

/// Up a bar, or by a value: from the last colour, dark, to the first at the top.
fn rising(colours: &[Rgb]) -> PaletteSpec {
    let n = colours.len();
    let start = GradientStop { pos: 0.0, color: colours[n - 1].scaled(DARK) };
    let rest = colours.iter().rev().enumerate();
    PaletteSpec::Stops(
        std::iter::once(start)
            .chain(rest.map(|(i, &color)| GradientStop { pos: (i + 1) as f32 / n as f32, color }))
            .collect(),
    )
}

/// Puts the cover's `colours` in place of an effect's. Its background and all else stay,
/// and so does an effect without colours of its own ([`takes_accent`]). One colour
/// stands in as the accent does, in its shades.
pub fn put_album(effect: &mut EffectSpec, colours: &[Rgb]) {
    let (main, all) = match colours {
        [] => return,
        [one] => return put_accent(effect, *one),
        [main, ..] => (*main, colours),
    };
    match effect {
        EffectSpec::Breathing { colors, .. }
        | EffectSpec::Chase { colors, .. }
        | EffectSpec::Rain { colors, .. }
        | EffectSpec::Twinkle { colors, .. } => {
            *colors = all.to_vec();
        }
        EffectSpec::Gradient { palette, .. }
        | EffectSpec::RainbowWave { palette, .. }
        | EffectSpec::Watercolour { palette, .. }
        | EffectSpec::Plasma { palette, .. } => *palette = round(all),
        EffectSpec::Gauge { palette, .. } => *palette = rising(all),
        EffectSpec::Audio(a) => a.palette = rising(all),
        // One colour, or flames of it.
        EffectSpec::Solid { .. } | EffectSpec::Sweep { .. } | EffectSpec::Fire { .. } => put_accent(effect, main),
        EffectSpec::SpectrumCycle { .. } | EffectSpec::ScreenAmbience(_) => {}
    }
}

impl LayerSpec {
    /// Whether it draws in the song's colours, once there are some: its switch is on and
    /// its effect has colours.
    pub fn in_album(&self) -> bool {
        self.album && takes_accent(&self.effect)
    }
}

/// Whether any of `layers` draws in the song's colours, hidden ones too.
pub(crate) fn any_in_album<'a>(layers: impl IntoIterator<Item = &'a LayerSpec>) -> bool {
    layers.into_iter().any(LayerSpec::in_album)
}

impl SceneSpec {
    /// Whether any layer (linked, a device's or a group's) draws in the song's colours.
    pub fn uses_album(&self) -> bool {
        let own = self.devices.values().chain(self.groups.values()).flat_map(|s| s.all_layers());
        any_in_album(self.layers.iter().chain(own))
    }

    /// Puts `colours` into the layers that draw in them. The accent then has no part in
    /// those: what they show are their colours.
    pub(crate) fn put_album(&mut self, colours: &[Rgb]) {
        let stacks = self.devices.values_mut().chain(self.groups.values_mut());
        let own = stacks.flat_map(|s| s.below.iter_mut().chain(&mut s.layers));
        for layer in self.layers.iter_mut().chain(own).filter(|l| l.in_album()) {
            put_album(&mut layer.effect, colours);
            layer.accent = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::{build, catalog};

    const SONG: [Rgb; 3] = [Rgb::new(255, 40, 0), Rgb::new(0, 90, 255), Rgb::new(255, 0, 170)];

    #[test]
    fn effects_take_the_covers_colours() {
        for info in catalog() {
            let mut e = info.example.clone();
            put_album(&mut e, &SONG);
            build(&e).expect("it builds");
            assert_eq!(e != info.example, takes_accent(&info.example), "{}", info.kind);
            let mut same = info.example.clone();
            put_album(&mut same, &[]);
            assert_eq!(same, info.example, "no song: as it is");
            let (mut one, mut accent) = (info.example.clone(), info.example.clone());
            put_album(&mut one, &SONG[..1]);
            put_accent(&mut accent, SONG[0]);
            assert_eq!(one, accent, "{}: one colour is shades of it", info.kind);
        }
    }

    #[test]
    fn palettes_go_round_and_bars_rise_to_the_main_colour() {
        let PaletteSpec::Stops(s) = round(&SONG) else { panic!() };
        assert_eq!(s.first().unwrap().color, s.last().unwrap().color, "no edge where it starts again");
        assert_eq!((s.len(), s.last().unwrap().pos), (4, 1.0));
        let PaletteSpec::Stops(s) = rising(&SONG) else { panic!() };
        assert_eq!((s[0].color, s[3].color), (SONG[2].scaled(DARK), SONG[0]));
        assert_eq!((s[0].pos, s[3].pos), (0.0, 1.0));
    }

    #[test]
    fn the_switch_is_saved_only_when_on() {
        let mut l = LayerSpec::new("l", EffectSpec::Solid { color: SONG[0] });
        assert!(serde_json::to_value(&l).unwrap().get("album").is_none());
        l.album = true;
        let json = serde_json::to_value(&l).unwrap();
        assert_eq!(json["album"], true);
        assert_eq!(serde_json::from_value::<LayerSpec>(json).unwrap(), l);
    }

    /// Each effect of the catalogue in a song's colours, for the website's test of its
    /// own recolouring (`web/test/accent.test.js`). `UPDATE_GOLDEN=1` writes it again.
    #[test]
    fn the_websites_recolouring_has_its_worked_examples() {
        let cases: Vec<serde_json::Value> = catalog()
            .into_iter()
            .flat_map(|info| {
                [1, 2, 3].map(|n| {
                    let mut out = info.example.clone();
                    put_album(&mut out, &SONG[..n]);
                    serde_json::json!({ "album": SONG[..n], "effect": info.example, "out": out })
                })
            })
            .collect();
        let text = serde_json::to_string_pretty(&cases).unwrap() + "\n";
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/test/fixtures/album-effects.json");
        if std::env::var_os("UPDATE_GOLDEN").is_some() {
            std::fs::write(&path, &text).unwrap();
        }
        assert_eq!(std::fs::read_to_string(&path).unwrap_or_default(), text, "UPDATE_GOLDEN=1 writes it again");
    }
}
