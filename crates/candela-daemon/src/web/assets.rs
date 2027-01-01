//! The website's files: compiled into the program, or read from `--web-dir` while
//! developing the website. Every file is served at its path under `web/`
//! (`index.html` at `/`), with `Cache-Control: no-cache` (the browser asks again
//! every time) and an ETag, so a file that hasn't changed costs a `304 Not
//! Modified`.
//!
//! The compiled-in files are also served under an address of their build,
//! `/v/<build>/<path>`, where `<build>` is a hash of all of them. The browser keeps
//! those for good (`immutable`) and never asks again, so opening the window costs
//! no request per file; `app.css` there has the sheets it imports joined into it.
//! `index.html`, asked again every time, names the build's address for the files
//! it loads, and the modules load each other by relative paths, so they all come
//! from the same build. A new version has another build: its page loads only its
//! own files, and a page of the old one that asks for an old build's file gets a
//! 404, never a file of the new version. With `--web-dir` nothing names the
//! build's address: every file comes from the folder, asked again every time.
//!
//! The files a phone reads when it puts Candela on its home screen ([`PHONE`]) have
//! one address only, so a new version isn't a new icon to it.

use super::St;
use crate::state::AppState;
use axum::Router;
use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use std::borrow::Cow;
use std::path::Path;
use std::sync::{Arc, LazyLock};

/// One file of the website.
pub(super) struct Asset {
    /// Where it is under `web/`, which is also its address.
    pub path: &'static str,
    /// The text compiled into the program.
    pub text: &'static str,
}

macro_rules! assets {
    ($($path:literal),* $(,)?) => {
        &[$(Asset { path: $path, text: include_str!(concat!("../../../../web/", $path)) }),*]
    };
}

/// Every file the website loads. A new module under `web/js/` goes here too; a test
/// checks that every file there and under `web/vendor/` is listed, and that every
/// import resolves.
pub(super) static ASSETS: &[Asset] = assets![
    "index.html",
    "app.css",
    "style.css",
    "kit.css",
    "css/kit/banner.css",
    "css/kit/button.css",
    "css/kit/clock-chart.css",
    "css/kit/colour.css",
    "css/kit/contrast-report.css",
    "css/kit/device-art.css",
    "css/kit/eq.css",
    "css/kit/fans.css",
    "css/kit/file-drop.css",
    "css/kit/gauge.css",
    "css/kit/gpu-map.css",
    "css/kit/graph.css",
    "css/kit/harvest.css",
    "css/kit/hotkey.css",
    "css/kit/input.css",
    "css/kit/keyboard.css",
    "css/kit/keymap.css",
    "css/kit/mousemap.css",
    "css/kit/legend.css",
    "css/kit/menu.css",
    "css/kit/meter.css",
    "css/kit/number.css",
    "css/kit/part-row.css",
    "css/kit/pins.css",
    "css/kit/popover.css",
    "css/kit/progress.css",
    "css/kit/qr.css",
    "css/kit/reading-picker.css",
    "css/kit/run-charts.css",
    "css/kit/secret.css",
    "css/kit/segmented.css",
    "css/kit/sensor-card.css",
    "css/kit/sensor-finder.css",
    "css/kit/sensor-row.css",
    "css/kit/setting-row.css",
    "css/kit/shape-area.css",
    "css/kit/sheet.css",
    "css/kit/sparkline.css",
    "css/kit/split.css",
    "css/kit/stat.css",
    "css/kit/status-chips.css",
    "css/kit/steps.css",
    "css/kit/swatches.css",
    "css/kit/table.css",
    "css/kit/tabs.css",
    "css/kit/theme-card.css",
    "css/kit/tile.css",
    "css/kit/timeline.css",
    "css/kit/tooltip.css",
    "css/pages/animation.css",
    "css/pages/appearance.css",
    "css/pages/audio.css",
    "css/pages/devices.css",
    "css/pages/game-effects.css",
    "css/pages/game-sessions.css",
    "css/pages/games.css",
    "css/pages/gpu.css",
    "css/pages/home.css",
    "css/pages/keyboard-games.css",
    "css/pages/keyboard.css",
    "css/pages/kit-data.css",
    "css/pages/led-ports.css",
    "css/pages/lighting.css",
    "css/pages/modules.css",
    "css/pages/monitor.css",
    "css/pages/osd.css",
    "css/pages/profiles.css",
    "css/pages/settings.css",
    "css/pages/shape.css",
    "css/safety.css",
    "css/shell.css",
    "css/shell/legacy.css",
    "css/shell/palette.css",
    "css/tokens.css",
    "icon.svg",
    "js/admin.js",
    "js/alert-notice.js",
    "js/app-window.js",
    "js/base/element.js",
    "js/base/lit.js",
    "js/base/page.js",
    "js/base/quiet.js",
    "js/core.js",
    "js/data.js",
    "js/drawings.js",
    "js/editors/ask-name.js",
    "js/editors/binding-curve.js",
    "js/editors/binding.js",
    "js/editors/board-shape.js",
    "js/editors/components.js",
    "js/editors/curve.js",
    "js/editors/detect.js",
    "js/editors/device-rule.js",
    "js/editors/effect-menu.js",
    "js/editors/effects.js",
    "js/editors/event-picker.js",
    "js/editors/layers.js",
    "js/editors/lcd-data-browser.js",
    "js/editors/lcd-designer.js",
    "js/editors/lcd-pictures.js",
    "js/editors/lcd-windows.js",
    "js/editors/led-filter.js",
    "js/editors/led-ports.js",
    "js/editors/memory-slots.js",
    "js/editors/monitor-setup.js",
    "js/editors/options.js",
    "js/editors/pack-games.js",
    "js/editors/pack.js",
    "js/editors/param-controls.js",
    "js/editors/part-art.js",
    "js/editors/part-picker.js",
    "js/editors/port-words.js",
    "js/editors/program-picker.js",
    "js/editors/share.js",
    "js/editors/signal-browser.js",
    "js/editors/sleep-look.js",
    "js/editors/sound-field.js",
    "js/editors/stage.js",
    "js/editors/start-menu-picker.js",
    "js/editors/thresholds.js",
    "js/firmware.js",
    "js/i18n/de/audio.js",
    "js/i18n/de/catalogue.js",
    "js/i18n/de/cooling.js",
    "js/i18n/de/devices.js",
    "js/i18n/de/drivers.js",
    "js/i18n/de/effects.js",
    "js/i18n/de/games.js",
    "js/i18n/de/guides.js",
    "js/i18n/de/home.js",
    "js/i18n/de/keyboard.js",
    "js/i18n/de/lighting.js",
    "js/i18n/de/modules.js",
    "js/i18n/de/monitor.js",
    "js/i18n/de/osd.js",
    "js/i18n/de/performance.js",
    "js/i18n/de/profiles.js",
    "js/i18n/de/readings.js",
    "js/i18n/de/screens.js",
    "js/i18n/de/service.js",
    "js/i18n/de/sessions.js",
    "js/i18n/de/settings.js",
    "js/i18n/de/shell.js",
    "js/i18n/de/system.js",
    "js/i18n/es/audio.js",
    "js/i18n/es/catalogue.js",
    "js/i18n/es/cooling.js",
    "js/i18n/es/devices.js",
    "js/i18n/es/drivers.js",
    "js/i18n/es/effects.js",
    "js/i18n/es/games.js",
    "js/i18n/es/guides.js",
    "js/i18n/es/home.js",
    "js/i18n/es/keyboard.js",
    "js/i18n/es/lighting.js",
    "js/i18n/es/modules.js",
    "js/i18n/es/monitor.js",
    "js/i18n/es/osd.js",
    "js/i18n/es/performance.js",
    "js/i18n/es/profiles.js",
    "js/i18n/es/readings.js",
    "js/i18n/es/screens.js",
    "js/i18n/es/service.js",
    "js/i18n/es/sessions.js",
    "js/i18n/es/settings.js",
    "js/i18n/es/shell.js",
    "js/i18n/es/system.js",
    "js/i18n/fr/audio.js",
    "js/i18n/fr/catalogue.js",
    "js/i18n/fr/cooling.js",
    "js/i18n/fr/devices.js",
    "js/i18n/fr/drivers.js",
    "js/i18n/fr/effects.js",
    "js/i18n/fr/games.js",
    "js/i18n/fr/guides.js",
    "js/i18n/fr/home.js",
    "js/i18n/fr/keyboard.js",
    "js/i18n/fr/lighting.js",
    "js/i18n/fr/modules.js",
    "js/i18n/fr/monitor.js",
    "js/i18n/fr/osd.js",
    "js/i18n/fr/performance.js",
    "js/i18n/fr/profiles.js",
    "js/i18n/fr/readings.js",
    "js/i18n/fr/screens.js",
    "js/i18n/fr/service.js",
    "js/i18n/fr/sessions.js",
    "js/i18n/fr/settings.js",
    "js/i18n/fr/shell.js",
    "js/i18n/fr/system.js",
    "js/i18n/pt-BR/audio.js",
    "js/i18n/pt-BR/catalogue.js",
    "js/i18n/pt-BR/cooling.js",
    "js/i18n/pt-BR/devices.js",
    "js/i18n/pt-BR/drivers.js",
    "js/i18n/pt-BR/effects.js",
    "js/i18n/pt-BR/games.js",
    "js/i18n/pt-BR/guides.js",
    "js/i18n/pt-BR/home.js",
    "js/i18n/pt-BR/keyboard.js",
    "js/i18n/pt-BR/lighting.js",
    "js/i18n/pt-BR/modules.js",
    "js/i18n/pt-BR/monitor.js",
    "js/i18n/pt-BR/osd.js",
    "js/i18n/pt-BR/performance.js",
    "js/i18n/pt-BR/profiles.js",
    "js/i18n/pt-BR/readings.js",
    "js/i18n/pt-BR/screens.js",
    "js/i18n/pt-BR/service.js",
    "js/i18n/pt-BR/sessions.js",
    "js/i18n/pt-BR/settings.js",
    "js/i18n/pt-BR/shell.js",
    "js/i18n/pt-BR/system.js",
    "js/install-job.js",
    "js/kit/banner.js",
    "js/kit/button.js",
    "js/kit/card.js",
    "js/kit/checkbox.js",
    "js/kit/clock-chart.js",
    "js/kit/clock.js",
    "js/kit/colour.js",
    "js/kit/contrast-report.js",
    "js/kit/control.js",
    "js/kit/device-art.js",
    "js/kit/dialog.js",
    "js/kit/display.js",
    "js/kit/eq.js",
    "js/kit/events.js",
    "js/kit/fans.js",
    "js/kit/field.js",
    "js/kit/file-drop.js",
    "js/kit/form-row.js",
    "js/kit/gauge.js",
    "js/kit/gpu-board.js",
    "js/kit/gpu-map.js",
    "js/kit/graph.js",
    "js/kit/harvest.js",
    "js/kit/help.js",
    "js/kit/hotkey.js",
    "js/kit/index.js",
    "js/kit/input.js",
    "js/kit/keyboard.js",
    "js/kit/keymap.js",
    "js/kit/mousemap.js",
    "js/kit/layout.js",
    "js/kit/legend.js",
    "js/kit/list.js",
    "js/kit/menu.js",
    "js/kit/meter.js",
    "js/kit/number.js",
    "js/kit/part-row.js",
    "js/kit/pins.js",
    "js/kit/popover.js",
    "js/kit/progress.js",
    "js/kit/qr.js",
    "js/kit/reading-picker.js",
    "js/kit/run-charts.js",
    "js/kit/secret.js",
    "js/kit/segmented.js",
    "js/kit/select.js",
    "js/kit/sensor-card.js",
    "js/kit/sensor-finder.js",
    "js/kit/sensor-row.js",
    "js/kit/setting-row.js",
    "js/kit/shape-area.js",
    "js/kit/sheet.js",
    "js/kit/signal-field.js",
    "js/kit/slider.js",
    "js/kit/sparkline.js",
    "js/kit/stat.js",
    "js/kit/status-chips.js",
    "js/kit/steps.js",
    "js/kit/swatches.js",
    "js/kit/switch.js",
    "js/kit/sync.js",
    "js/kit/table.js",
    "js/kit/tabs.js",
    "js/kit/theme-card.js",
    "js/kit/tile.js",
    "js/kit/timeline.js",
    "js/kit/toast.js",
    "js/kit/tooltip.js",
    "js/kit/value-table.js",
    "js/language.js",
    "js/lib/accent.js",
    "js/lib/accept.js",
    "js/lib/actions.js",
    "js/lib/adapters.js",
    "js/lib/admin-restart.js",
    "js/lib/agents.js",
    "js/lib/alerts.js",
    "js/lib/ambience-maps.js",
    "js/lib/anim-cells.js",
    "js/lib/animation.js",
    "js/lib/animations.js",
    "js/lib/api.js",
    "js/lib/areas.js",
    "js/lib/audio-apps.js",
    "js/lib/audio-sources.js",
    "js/lib/audio.js",
    "js/lib/bindings.js",
    "js/lib/board-sensors.js",
    "js/lib/board.js",
    "js/lib/brands.js",
    "js/lib/buttons.js",
    "js/lib/capture.js",
    "js/lib/chart-readings.js",
    "js/lib/clock-chart.js",
    "js/lib/color.js",
    "js/lib/companions.js",
    "js/lib/cooler.js",
    "js/lib/credits.js",
    "js/lib/curve.js",
    "js/lib/device-words.js",
    "js/lib/devices.js",
    "js/lib/drawing-cache.js",
    "js/lib/drawing.js",
    "js/lib/edit-history.js",
    "js/lib/effect-catalogue.js",
    "js/lib/effect-words.js",
    "js/lib/event-words.js",
    "js/lib/eq.js",
    "js/lib/fans.js",
    "js/lib/finger-slider.js",
    "js/lib/firmware-downloads.js",
    "js/lib/focus.js",
    "js/lib/format.js",
    "js/lib/frames.js",
    "js/lib/game-diagnostics.js",
    "js/lib/game-effect-starts.js",
    "js/lib/game-effects.js",
    "js/lib/game-hold.js",
    "js/lib/game-keys.js",
    "js/lib/game-library.js",
    "js/lib/game-lighting.js",
    "js/lib/gpu-bench.js",
    "js/lib/gpu-live.js",
    "js/lib/gpu-test.js",
    "js/lib/gpu-tune.js",
    "js/lib/gpu-words.js",
    "js/lib/gpu.js",
    "js/lib/guide-words.js",
    "js/lib/guided-setup.js",
    "js/lib/hardware.js",
    "js/lib/heat.js",
    "js/lib/history-range.js",
    "js/lib/history.js",
    "js/lib/hotkey.js",
    "js/lib/i18n.js",
    "js/lib/installs.js",
    "js/lib/key-places.js",
    "js/lib/key-signs.js",
    "js/lib/key-test.js",
    "js/lib/keyboard.js",
    "js/lib/layers.js",
    "js/lib/lcd-data.js",
    "js/lib/lcd-design.js",
    "js/lib/lcd-lighting.js",
    "js/lib/lcd-pictures.js",
    "js/lib/lcd.js",
    "js/lib/led-parts.js",
    "js/lib/list-change.js",
    "js/lib/look-files.js",
    "js/lib/maker-games.js",
    "js/lib/markdown.js",
    "js/lib/micfx.js",
    "js/lib/mixes.js",
    "js/lib/module-words.js",
    "js/lib/number.js",
    "js/lib/osd.js",
    "js/lib/page-key.js",
    "js/lib/part-drawings.js",
    "js/lib/pattern-draw.js",
    "js/lib/pattern.js",
    "js/lib/pinch.js",
    "js/lib/place.js",
    "js/lib/points-text.js",
    "js/lib/portable.js",
    "js/lib/private.js",
    "js/lib/profiles.js",
    "js/lib/qr.js",
    "js/lib/quick.js",
    "js/lib/quick-lighting.js",
    "js/lib/reading-devices.js",
    "js/lib/reading-names.js",
    "js/lib/route.js",
    "js/lib/scenes.js",
    "js/lib/schedule.js",
    "js/lib/screen-window.js",
    "js/lib/search.js",
    "js/lib/select-commit.js",
    "js/lib/sensor-parts.js",
    "js/lib/series.js",
    "js/lib/service-notes.js",
    "js/lib/service.js",
    "js/lib/sessions.js",
    "js/lib/shape-draw.js",
    "js/lib/shape-forms.js",
    "js/lib/shape-frames.js",
    "js/lib/shape-outline.js",
    "js/lib/signals.js",
    "js/lib/sounds.js",
    "js/lib/space.js",
    "js/lib/stored.js",
    "js/lib/system-words.js",
    "js/lib/takes.js",
    "js/lib/util.js",
    "js/lib/version.js",
    "js/lib/wavelink.js",
    "js/lib/who-hears.js",
    "js/lib/wt-overspeed.js",
    "js/live-picture.js",
    "js/main.js",
    "js/notices.js",
    "js/pawnio.js",
    "js/pages/adapter-editor.js",
    "js/pages/adapters.js",
    "js/pages/agents.js",
    "js/pages/audio-import.js",
    "js/pages/audio.js",
    "js/pages/audio/effects.js",
    "js/pages/audio/extras.js",
    "js/pages/audio/measure.js",
    "js/pages/audio/mixes.js",
    "js/pages/audio/noise.js",
    "js/pages/audio/player.js",
    "js/pages/audio/profiles.js",
    "js/pages/audio/programs.js",
    "js/pages/audio/strip.js",
    "js/pages/audio/test.js",
    "js/pages/audio/wavelink.js",
    "js/pages/audio/who.js",
    "js/pages/capture.js",
    "js/pages/devices.js",
    "js/pages/devices/cooler.js",
    "js/pages/devices/detail.js",
    "js/pages/devices/group.js",
    "js/pages/devices/handback.js",
    "js/pages/devices/key-test.js",
    "js/pages/devices/list.js",
    "js/pages/devices/model.js",
    "js/pages/devices/notices.js",
    "js/pages/devices/overview.js",
    "js/pages/devices/reconnect.js",
    "js/pages/devices/settings.js",
    "js/pages/devices/tabs.js",
    "js/pages/devices/unopened.js",
    "js/pages/fan-import.js",
    "js/pages/fan-test.js",
    "js/pages/fans.js",
    "js/pages/game-sessions.js",
    "js/pages/game-settings.js",
    "js/pages/games-companions.js",
    "js/pages/games-integrations.js",
    "js/pages/games-library.js",
    "js/pages/games.js",
    "js/pages/gpu-bench.js",
    "js/pages/gpu-import.js",
    "js/pages/gpu-overview.js",
    "js/pages/gpu-readings.js",
    "js/pages/gpu-presets.js",
    "js/pages/gpu-test.js",
    "js/pages/gpu-tune.js",
    "js/pages/gpu.js",
    "js/pages/home.js",
    "js/pages/home/boards.js",
    "js/pages/home/editor.js",
    "js/pages/home/hardware.js",
    "js/pages/home/lighting.js",
    "js/pages/home/live.js",
    "js/pages/home/model.js",
    "js/pages/keyboard.js",
    "js/pages/keyboard/board-pick.js",
    "js/pages/keyboard/games.js",
    "js/pages/keyboard/hotkey-dialog.js",
    "js/pages/keyboard/hotkeys.js",
    "js/pages/keyboard/layout-editor.js",
    "js/pages/keyboard/layout-words.js",
    "js/pages/keyboard/layouts.js",
    "js/pages/keyboard/spare-left.js",
    "js/pages/keyboard/stored-dialog.js",
    "js/pages/keyboard/stored.js",
    "js/pages/kit-data.js",
    "js/pages/kit-inputs.js",
    "js/pages/kit-messages.js",
    "js/pages/kit-overlays.js",
    "js/pages/kit-theme.js",
    "js/pages/kit.js",
    "js/pages/lighting-canvas.js",
    "js/pages/lighting-effects.js",
    "js/pages/lighting-import.js",
    "js/pages/lighting-layout.js",
    "js/pages/lighting-looks.js",
    "js/pages/lighting-stage.js",
    "js/pages/lighting.js",
    "js/pages/module-custom.js",
    "js/pages/module-makers.js",
    "js/pages/module-switches.js",
    "js/pages/modules.js",
    "js/pages/netlights.js",
    "js/pages/osd.js",
    "js/pages/osd/inspector.js",
    "js/pages/osd/items.js",
    "js/pages/osd/preview.js",
    "js/pages/osd/rail.js",
    "js/pages/osd/settings.js",
    "js/pages/performance.js",
    "js/pages/profile-devices.js",
    "js/pages/profile-look.js",
    "js/pages/profiles.js",
    "js/pages/screens.js",
    "js/pages/sensors.js",
    "js/pages/sensors-alerts.js",
    "js/pages/sensors-calculated.js",
    "js/pages/sensors-cards.js",
    "js/pages/sensors-events.js",
    "js/pages/sensors-games.js",
    "js/pages/sensors-overview.js",
    "js/pages/sensors-session.js",
    "js/pages/settings.js",
    "js/pages/settings/ambience.js",
    "js/pages/settings/appearance-gallery.js",
    "js/pages/settings/appearance.js",
    "js/pages/settings/backup-words.js",
    "js/pages/settings/backup.js",
    "js/pages/settings/board.js",
    "js/pages/settings/developer.js",
    "js/pages/settings/devices.js",
    "js/pages/settings/general.js",
    "js/pages/settings/home-assistant.js",
    "js/pages/settings/lighting.js",
    "js/pages/settings/parts.js",
    "js/pages/settings/quick.js",
    "js/pages/settings/report.js",
    "js/pages/settings/search-index.js",
    "js/pages/settings/sensors.js",
    "js/pages/settings/source.js",
    "js/pages/settings/store.js",
    "js/pages/settings/system.js",
    "js/pages/settings/tab-about.js",
    "js/pages/settings/tab-connections.js",
    "js/pages/settings/tab-expert.js",
    "js/pages/settings/tab-general.js",
    "js/pages/settings/tab-pc.js",
    "js/pages/settings/tab-updates.js",
    "js/pages/settings/theme-import.js",
    "js/pages/settings/theme-parts.js",
    "js/pages/settings/theme-words.js",
    "js/pages/settings/update-versions.js",
    "js/pages/settings/updates.js",
    "js/pages/settings/values.js",
    "js/pages/wt-overspeed.js",
    "js/screen-window.js",
    "js/shell.js",
    "js/shell/app.js",
    "js/shell/banners.js",
    "js/shell/header.js",
    "js/shell/machines.js",
    "js/shell/monitors.js",
    "js/shell/more.js",
    "js/shell/now-state.js",
    "js/shell/now.js",
    "js/shell/pages.js",
    "js/shell/palette.js",
    "js/shell/providers.js",
    "js/shell/quick-lighting.js",
    "js/shell/search.js",
    "js/shell/shortcuts.js",
    "js/shell/state.js",
    "js/shell/words.js",
    "js/start-key.js",
    "js/state.js",
    "js/theme/appearance.js",
    "js/theme/apply.js",
    "js/theme/css.js",
    "js/theme/engine.js",
    "js/theme/roles.js",
    "js/ui.js",
    "js/updates.js",
    "vendor/lit-all.min.js",
    "vendor/signals-core.js",
    "js/editors/animation/areas.js",
    "js/editors/animation/curve-box.js",
    "js/editors/animation/data.js",
    "js/editors/animation/draw.js",
    "js/editors/animation/editor.js",
    "js/editors/animation/inspector.js",
    "js/editors/animation/pattern-colours.js",
    "js/editors/animation/pattern-editor.js",
    "js/editors/animation/pattern-fields.js",
    "js/editors/animation/pattern-frames.js",
    "js/editors/animation/pattern-pad.js",
    "js/editors/animation/pattern-shapes.js",
    "js/editors/animation/pattern-tools.js",
    "js/editors/animation/presets.js",
    "js/editors/animation/preview.js",
    "js/editors/animation/shape-fields.js",
    "js/editors/animation/shape-marks.js",
    "js/editors/animation/shape-pad.js",
    "js/editors/animation/shape-place.js",
    "js/editors/animation/shape-stage.js",
    "js/editors/animation/shape-words.js",
    "js/editors/animation/tiles.js",
    "js/editors/animation/timeline.js",
    "js/editors/animation/words.js",
    "js/pages/game-effects/card.js",
    "js/pages/game-effects/effect-page.js",
    "js/pages/game-effects/event-page.js",
    "js/pages/game-effects/level-bar.js",
    "js/pages/game-effects/maker-page.js",
    "js/pages/game-effects/scene.js",
    "js/pages/game-effects/words.js",
];

/// What a phone or a browser reads to put Candela on its home screen, with its type:
/// the manifest and the icons, which `app/candela-app/resources/make-icon.py` draws.
static PHONE: &[(&str, &[u8], &str)] = &[
    ("manifest.webmanifest", include_bytes!("../../../../web/manifest.webmanifest"), "application/manifest+json"),
    ("icons/app-192.png", include_bytes!("../../../../web/icons/app-192.png"), "image/png"),
    ("icons/app-512.png", include_bytes!("../../../../web/icons/app-512.png"), "image/png"),
    ("icons/app-maskable-512.png", include_bytes!("../../../../web/icons/app-maskable-512.png"), "image/png"),
    ("icons/apple-touch-icon.png", include_bytes!("../../../../web/icons/apple-touch-icon.png"), "image/png"),
];

/// The screens' own font, at this address for the screen designer, which draws its
/// text with it: the file the screens are drawn with, so nothing is kept twice.
const SCREEN_FONT: &str = "/fonts/barlow-semibold.ttf";

#[cfg(test)]
pub(super) const INDEX_HTML: &str = include_str!("../../../../web/index.html");

/// The build of the compiled-in files: a hash of every file but `index.html`, which
/// is never kept (it names the build).
static BUILD: LazyLock<String> = LazyLock::new(|| {
    let mut h = Fnv::new();
    for a in ASSETS.iter().filter(|a| a.path != "index.html") {
        h.add(a.path.as_bytes());
        h.add(&[0]);
        h.add(a.text.as_bytes());
        h.add(&[0]);
    }
    format!("{:016x}", h.0)
});

/// `index.html` as it is served with the compiled-in files: what it loads from
/// the build's address.
static INDEX: LazyLock<String> = LazyLock::new(|| {
    let index = ASSETS
        .iter()
        .find(|a| a.path == "index.html")
        .expect("index.html is listed");
    with_build(index.text, &BUILD)
});

/// A page that names the build's address for every file of the website it loads:
/// `href="/app.css"` becomes `href="/v/<build>/app.css"`, and `src="/…"` the same.
fn with_build(page: &str, build: &str) -> String {
    let mut out = page.to_string();
    for a in ASSETS.iter().filter(|a| a.path != "index.html") {
        for attribute in ["href", "src"] {
            out = out.replace(
                &format!("{attribute}=\"/{}\"", a.path),
                &format!("{attribute}=\"/v/{build}/{}\"", a.path),
            );
        }
    }
    out
}

/// The text of compiled-in file `i` as it is served: `index.html` names the build.
fn text_of(i: usize) -> &'static str {
    if ASSETS[i].path == "index.html" {
        INDEX.as_str()
    } else {
        ASSETS[i].text
    }
}

/// ETags of the compiled-in files as they are served, in the order of [`ASSETS`].
static ETAGS: LazyLock<Vec<String>> =
    LazyLock::new(|| (0..ASSETS.len()).map(|i| etag(text_of(i).as_bytes())).collect());

/// The compiled-in files as the build's address serves them, with their ETags, in
/// the order of [`ASSETS`]: `app.css` with the sheets it imports joined into it
/// (one request instead of one per sheet), the others as at their own path.
static KEPT_FILES: LazyLock<Vec<(Cow<'static, str>, String)>> = LazyLock::new(|| {
    (0..ASSETS.len())
        .map(|i| {
            let text = if ASSETS[i].path == "app.css" {
                Cow::Owned(join_sheets(ASSETS[i].text))
            } else {
                Cow::Borrowed(text_of(i))
            };
            let tag = etag(text.as_bytes());
            (text, tag)
        })
        .collect()
});

/// `app.css` with the sheets it imports joined into it: each
/// `@import url("…") layer(x);` line becomes `@layer x { … }` holding the sheet, in
/// the same place, which puts its rules in the same layer and order as the import
/// did. The sheets import nothing themselves, and their only `url()`s are `data:`
/// ones, so they read the same from any address (a test checks both).
fn join_sheets(app: &str) -> String {
    let sheets: usize = ASSETS.iter().filter(|a| a.path.ends_with(".css")).map(|a| a.text.len()).sum();
    let mut out = String::with_capacity(app.len() + sheets);
    for line in app.split_inclusive('\n') {
        let sheet = line
            .trim_end()
            .strip_prefix("@import url(\"")
            .and_then(|rest| rest.split_once("\") layer("))
            .and_then(|(path, layer)| Some((path, layer.strip_suffix(");")?)))
            .and_then(|(path, layer)| Some((ASSETS.iter().find(|a| a.path == path)?, layer)));
        match sheet {
            Some((sheet, layer)) => {
                out.push_str("@layer ");
                out.push_str(layer);
                out.push_str(" {\n");
                out.push_str(sheet.text);
                out.push_str("\n}\n");
            }
            None => out.push_str(line),
        }
    }
    out
}

/// How long the browser keeps a file of the build's address: a year (the most it
/// takes), without asking again.
const KEPT: &str = "public, max-age=31536000, immutable";

/// The routes of every file, for the main router: at its own path, and but for
/// `index.html` and the files of [`PHONE`] at the build's address.
pub(super) fn routes() -> Router<Arc<AppState>> {
    let phone = PHONE.iter().fold(Router::new(), |router, &(path, bytes, kind)| {
        router.route(
            &format!("/{path}"),
            get(move |headers: HeaderMap| async move {
                answer(bytes, kind, Cow::Owned(etag(bytes)), "no-cache", &headers)
            }),
        )
    });
    let phone = phone.route(
        SCREEN_FONT,
        get(|headers: HeaderMap| async move {
            let bytes = candela_lcd::render::text::FONT_DATA;
            answer(bytes, "font/ttf", Cow::Owned(etag(bytes)), "no-cache", &headers)
        }),
    );
    ASSETS
        .iter()
        .enumerate()
        .fold(phone, |router, (i, asset)| {
            if asset.path == "index.html" {
                return router.route(
                    "/",
                    get(move |State(s): St, headers: HeaderMap| async move {
                        serve(s.overrides.web_dir.as_deref(), i, &headers).await
                    }),
                );
            }
            router
                .route(
                    &format!("/{}", asset.path),
                    get(move |State(s): St, headers: HeaderMap| async move {
                        serve(s.overrides.web_dir.as_deref(), i, &headers).await
                    }),
                )
                .route(
                    &format!("/v/{}/{}", *BUILD, asset.path),
                    get(move |headers: HeaderMap| async move {
                        let (text, tag) = &KEPT_FILES[i];
                        let kind = content_type(ASSETS[i].path);
                        answer(text.as_ref(), kind, Cow::Borrowed(tag.as_str()), KEPT, &headers)
                    }),
                )
        })
}

/// Answers for file `i` of [`ASSETS`] at its own path: from `web_dir` when it has
/// the file (a missing or unreadable one falls back to the compiled-in copy, with
/// a warning), else as compiled in.
async fn serve(web_dir: Option<&Path>, i: usize, headers: &HeaderMap) -> Response {
    let asset = &ASSETS[i];
    let mut text = Cow::Borrowed(text_of(i));
    let mut tag = Cow::Borrowed(ETAGS[i].as_str());
    if let Some(dir) = web_dir {
        let path = dir.join(asset.path);
        match tokio::fs::read_to_string(&path).await {
            Ok(fresh) => {
                tag = Cow::Owned(etag(fresh.as_bytes()));
                text = Cow::Owned(fresh);
            }
            Err(e) => {
                tracing::warn!("--web-dir {}: {e}", path.display());
                // The rest comes from the folder too: the page as written.
                if asset.path == "index.html" {
                    tag = Cow::Owned(etag(asset.text.as_bytes()));
                    text = Cow::Borrowed(asset.text);
                }
            }
        }
    }
    answer(text, content_type(asset.path), tag, "no-cache", headers)
}

/// The answer of a file of type `kind`: its `content`, or `304 Not Modified` when the
/// request names its `tag`.
fn answer(
    content: impl Into<Body>,
    kind: &'static str,
    tag: Cow<'_, str>,
    cache: &'static str,
    headers: &HeaderMap,
) -> Response {
    let etag_value = HeaderValue::from_str(&tag).expect("an ETag is ASCII");
    let cache = (header::CACHE_CONTROL, HeaderValue::from_static(cache));
    if matches_etag(headers, &tag) {
        return (
            StatusCode::NOT_MODIFIED,
            [cache, (header::ETAG, etag_value)],
        )
            .into_response();
    }
    (
        [
            (header::CONTENT_TYPE, HeaderValue::from_static(kind)),
            cache,
            (header::ETAG, etag_value),
        ],
        content.into(),
    )
        .into_response()
}

/// The `Content-Type` of a file, by its extension.
fn content_type(path: &str) -> &'static str {
    match path.rsplit_once('.').map(|(_, ext)| ext) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("svg") => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

/// The 64-bit FNV-1a hash. Not a security measure, only a way to tell versions
/// of the files apart.
struct Fnv(u64);

impl Fnv {
    fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    fn add(&mut self, bytes: &[u8]) {
        self.0 = bytes.iter().fold(self.0, |h, &b| {
            (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
        });
    }
}

/// A strong ETag for some content: its hash, quoted.
pub(super) fn etag(bytes: &[u8]) -> String {
    let mut h = Fnv::new();
    h.add(bytes);
    format!("\"{:016x}\"", h.0)
}

/// Whether the request's `If-None-Match` names `tag` (or is `*`). Weak tags
/// (`W/"…"`) count: the comparison for `If-None-Match` is the weak one.
fn matches_etag(headers: &HeaderMap, tag: &str) -> bool {
    headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .any(|v| {
            v.split(',')
                .map(str::trim)
                .any(|t| t == "*" || t.strip_prefix("W/").unwrap_or(t) == tag)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    /// The `web/` folder of the source tree.
    fn web_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../web")
    }

    fn listed() -> BTreeSet<&'static str> {
        ASSETS.iter().map(|a| a.path).collect()
    }

    /// Every file with the extension `ext` under `dir`, relative to `web/`.
    fn files_with(dir: &Path, ext: &str, out: &mut BTreeSet<String>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                files_with(&path, ext, out);
            } else if path.extension().is_some_and(|e| e == ext) {
                let rel = path.strip_prefix(web_dir()).unwrap();
                out.insert(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }

    /// The module paths a file imports (`import … from '…'`, `import '…'`,
    /// `import('…')` and `export … from '…'`), resolved against the file's own
    /// folder, or against `web/` for a path that starts with `/`.
    fn imports(path: &str, text: &str) -> Vec<String> {
        specifiers(text)
            .into_iter()
            .map(|target| {
                let mut parts: Vec<&str> = path.split('/').collect();
                parts.pop();
                if target.starts_with('/') {
                    parts.clear();
                }
                for seg in target.split('/') {
                    match seg {
                        "" | "." => {}
                        ".." => {
                            parts.pop();
                        }
                        s => parts.push(s),
                    }
                }
                parts.join("/")
            })
            .collect()
    }

    /// The module specifiers of a file's imports, as written.
    fn specifiers(text: &str) -> Vec<&str> {
        let word = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '$' || c == '.';
        let mut out = Vec::new();
        let found = text
            .match_indices("import")
            .chain(text.match_indices("export"));
        for (at, keyword) in found {
            if text[..at].chars().next_back().is_some_and(word) {
                continue;
            }
            let after = &text[at + keyword.len()..];
            if after.chars().next().is_some_and(word) {
                continue;
            }
            let rest = after.trim_start();
            // `import '…'` only starts a line: text such as 'Export and import' doesn't.
            let starts_line = text[..at].rsplit('\n').next().is_none_or(|l| l.trim().is_empty());
            let spec = if keyword == "import"
                && (rest.starts_with('(')
                    || (starts_line && (rest.starts_with('\'') || rest.starts_with('"'))))
            {
                rest.trim_start_matches('(').trim_start()
            } else if let Some(from) = rest.find("from") {
                // `import x from '…'`, `import { a, b } from '…'`, `import * as m from '…'`:
                // nothing but names, braces, commas and spaces before `from`.
                let clause = &rest[..from];
                if clause.trim().is_empty()
                    || !clause
                        .chars()
                        .all(|c| (word(c) && c != '.') || c.is_whitespace() || "{},*".contains(c))
                {
                    continue;
                }
                rest[from + "from".len()..].trim_start()
            } else {
                continue;
            };
            let Some(quote) = spec.chars().next().filter(|c| *c == '\'' || *c == '"') else {
                continue;
            };
            let Some(end) = spec[1..].find(quote) else {
                continue;
            };
            out.push(&spec[1..1 + end]);
        }
        out
    }

    #[test]
    fn every_module_on_disk_is_served() {
        let mut on_disk = BTreeSet::new();
        files_with(&web_dir().join("js"), "js", &mut on_disk);
        files_with(&web_dir().join("vendor"), "js", &mut on_disk);
        // The components' sheets, which app.css imports.
        files_with(&web_dir().join("css"), "css", &mut on_disk);
        let listed = listed();
        let missing: Vec<_> = on_disk
            .iter()
            .filter(|p| !listed.contains(p.as_str()))
            .collect();
        assert!(missing.is_empty(), "add these to ASSETS: {missing:?}");
        assert!(
            listed
                .iter()
                .all(|p| p.ends_with(".js") || !p.starts_with("js/"))
        );
    }

    #[test]
    fn every_import_resolves_to_a_served_file() {
        let listed = listed();
        let mut seen = 0;
        // The vendored libraries are bundles of their own that import nothing.
        for asset in ASSETS
            .iter()
            .filter(|a| a.path.ends_with(".js") && !a.path.starts_with("vendor/"))
        {
            for target in imports(asset.path, asset.text) {
                seen += 1;
                assert!(
                    listed.contains(target.as_str()),
                    "{} imports {target}, which isn't served",
                    asset.path
                );
            }
            // Relative, so that the files of a build load each other from its
            // address: `/js/x.js` would load the file a second time, from elsewhere.
            for spec in specifiers(asset.text) {
                assert!(
                    spec.starts_with("./") || spec.starts_with("../"),
                    "{} imports {spec}: write it relative to the file",
                    asset.path
                );
            }
        }
        assert!(seen > 50, "the imports were found ({seen})");
        // The page loads the entry module and app.css by these addresses, and app.css
        // puts each sheet in its cascade layer (web/test/style.test.js checks that
        // every sheet is imported there).
        assert!(INDEX_HTML.contains(r#"<script type="module" src="/js/main.js"></script>"#));
        assert!(INDEX_HTML.contains(r#"<link rel="stylesheet" href="/app.css">"#));
        // Its sheets by paths relative to it, so they come from the same build.
        let app = ASSETS.iter().find(|a| a.path == "app.css").unwrap().text;
        for sheet in ["style.css", "kit.css", "css/tokens.css"] {
            assert!(app.contains(&format!("@import url(\"{sheet}\") layer(")), "app.css doesn't import {sheet}");
        }
        // Every sheet app.css imports is served (the kit's components have one each,
        // web/css/kit/), by a path relative to app.css, so it comes from the same build.
        let sheets: Vec<&str> = app
            .split("@import url(\"")
            .skip(1)
            .filter_map(|l| l.split('"').next())
            .collect();
        assert!(sheets.len() > 2, "the imports of app.css were found ({})", sheets.len());
        for sheet in sheets {
            assert!(!sheet.starts_with('/'), "app.css imports {sheet}: write it relative");
            assert!(listed.contains(sheet), "app.css imports {sheet}, which isn't served");
        }
    }

    #[test]
    fn imports_are_found_and_resolved() {
        let text = "import { a, b } from './core.js';\nimport '../pages/x.js';\nconst m = await import('./lib/y.js');\n// imports nothing: important. The import from 'the service'.\nconst p = panel('Files', { hint: 'Export and import' });\n";
        assert_eq!(
            imports("js/pages/z.js", text),
            ["js/pages/core.js", "js/pages/x.js", "js/pages/lib/y.js"]
        );
        assert_eq!(
            imports("js/main.js", "import {\n  q,\n} from './ui.js';"),
            ["js/ui.js"]
        );
        // Re-exports, and rooted paths.
        let text = "import './quiet.js';\nexport * from '/vendor/lit.js';\nexport { a, b } from '../x.js';\nexport const c = 1;\n// export from here.\n";
        assert_eq!(
            imports("js/base/lit.js", text),
            ["js/base/quiet.js", "vendor/lit.js", "js/x.js"]
        );
        assert_eq!(specifiers(text), ["./quiet.js", "/vendor/lit.js", "../x.js"]);
    }

    #[test]
    fn types_and_tags() {
        assert_eq!(content_type("index.html"), "text/html; charset=utf-8");
        assert_eq!(
            content_type("js/lib/util.js"),
            "text/javascript; charset=utf-8"
        );
        assert_eq!(content_type("style.css"), "text/css; charset=utf-8");
        assert_eq!(content_type("icon.svg"), "image/svg+xml");
        assert_eq!(etag(b"a"), etag(b"a"));
        assert_ne!(etag(b"a"), etag(b"b"));
        assert!(etag(b"").starts_with('"') && etag(b"").ends_with('"'));
        let mut h = HeaderMap::new();
        assert!(!matches_etag(&h, "\"1\""));
        h.insert(
            header::IF_NONE_MATCH,
            HeaderValue::from_static("\"0\", W/\"1\""),
        );
        assert!(matches_etag(&h, "\"1\""));
        assert!(!matches_etag(&h, "\"2\""));
        h.insert(header::IF_NONE_MATCH, HeaderValue::from_static("*"));
        assert!(matches_etag(&h, "\"2\""));
    }

    #[tokio::test]
    async fn the_router_serves_every_file_with_its_type_and_tag() {
        use crate::config::{Config, Overrides};
        use axum::http::Request;
        use tower::ServiceExt;

        let dir = std::env::temp_dir().join(format!("candela-web-assets-{}", std::process::id()));
        let overrides = Overrides {
            no_hid: true,
            ..Default::default()
        };
        let state = AppState::new(Config::default(), dir.join("config.json"), overrides);
        let get = |uri: String, tag: Option<&str>| {
            let mut req = Request::builder().uri(uri).header("host", "127.0.0.1:7733");
            if let Some(tag) = tag {
                req = req.header(header::IF_NONE_MATCH, tag);
            }
            super::super::router(Arc::clone(&state)).oneshot(req.body(Body::empty()).unwrap())
        };
        for (i, asset) in ASSETS.iter().enumerate() {
            let own = if asset.path == "index.html" {
                "/".to_string()
            } else {
                format!("/{}", asset.path)
            };
            // At its own path, asked again every time; at the build's address,
            // kept (index.html, which names the build, has none).
            let mut uris = vec![(own, "no-cache", text_of(i), ETAGS[i].as_str())];
            if asset.path != "index.html" {
                let (text, tag) = &KEPT_FILES[i];
                uris.push((format!("/v/{}/{}", *BUILD, asset.path), KEPT, text.as_ref(), tag.as_str()));
            }
            for (uri, cache, text, tag) in uris {
                let resp = get(uri.clone(), None).await.unwrap();
                assert_eq!(resp.status(), StatusCode::OK, "{uri}");
                assert_eq!(
                    resp.headers()[header::CONTENT_TYPE],
                    content_type(asset.path),
                    "{uri}"
                );
                assert_eq!(resp.headers()[header::CACHE_CONTROL], cache, "{uri}");
                assert_eq!(resp.headers()[header::ETAG], tag, "{uri}");
                assert_eq!(body(resp).await, text, "{uri}");
                let resp = get(uri.clone(), Some(tag)).await.unwrap();
                assert_eq!(resp.status(), StatusCode::NOT_MODIFIED, "{uri}");
                assert_eq!(resp.headers()[header::ETAG], tag, "{uri}");
                assert!(body(resp).await.is_empty());
            }
        }
        // The files of a phone's home screen have the one address the page names.
        for &(path, bytes, kind) in PHONE {
            let resp = get(format!("/{path}"), None).await.unwrap();
            assert_eq!(resp.status(), StatusCode::OK, "{path}");
            assert_eq!(resp.headers()[header::CONTENT_TYPE], kind, "{path}");
            assert_eq!(resp.headers()[header::CACHE_CONTROL], "no-cache", "{path}");
            let tag = resp.headers()[header::ETAG].to_str().unwrap().to_string();
            assert_eq!(axum::body::to_bytes(resp.into_body(), 1 << 22).await.unwrap(), bytes, "{path}");
            let resp = get(format!("/{path}"), Some(&tag)).await.unwrap();
            assert_eq!(resp.status(), StatusCode::NOT_MODIFIED, "{path}");
        }
        // The screens' font, for the screen designer: the very file the screens draw with.
        let resp = get(SCREEN_FONT.into(), None).await.unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(resp.headers()[header::CONTENT_TYPE], "font/ttf");
        assert_eq!(
            axum::body::to_bytes(resp.into_body(), 1 << 22).await.unwrap(),
            candela_lcd::render::text::FONT_DATA
        );
        // The page loads its files from the build's address.
        let page = body(get("/".into(), None).await.unwrap()).await;
        assert!(page.contains(&format!(r#"<script type="module" src="/v/{}/js/main.js"></script>"#, *BUILD)), "{page}");
        // Another build's files are not here: a page of an older version gets
        // nothing rather than a file of this one. The single script of older
        // versions is gone.
        for gone in ["/v/0123456789abcdef/js/main.js", "/v/js/main.js", "/app.js"] {
            assert_eq!(
                get(gone.into(), None).await.unwrap().status(),
                StatusCode::NOT_FOUND,
                "{gone}"
            );
        }
        state
            .shutdown
            .store(true, std::sync::atomic::Ordering::SeqCst);
        let _ = std::fs::remove_dir_all(&dir);
    }

    async fn body(resp: Response) -> String {
        let bytes = axum::body::to_bytes(resp.into_body(), 1 << 22)
            .await
            .unwrap();
        String::from_utf8(bytes.to_vec()).unwrap()
    }

    #[tokio::test]
    async fn web_dir_files_win_and_missing_ones_fall_back() {
        let dir = std::env::temp_dir().join(format!("candela-web-dir-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("js")).unwrap();
        std::fs::write(dir.join("js/main.js"), "console.log('from disk');\n").unwrap();
        let main = ASSETS.iter().position(|a| a.path == "js/main.js").unwrap();
        let css = ASSETS.iter().position(|a| a.path == "style.css").unwrap();

        let resp = serve(Some(&dir), main, &HeaderMap::new()).await;
        assert_eq!(resp.status(), StatusCode::OK);
        let tag = resp.headers()[header::ETAG].to_str().unwrap().to_string();
        assert_eq!(tag, etag(b"console.log('from disk');\n"));
        assert_ne!(tag, ETAGS[main], "the file on disk has its own tag");
        assert_eq!(body(resp).await, "console.log('from disk');\n");

        // Not in the folder: the compiled-in copy.
        let resp = serve(Some(&dir), css, &HeaderMap::new()).await;
        assert_eq!(resp.headers()[header::ETAG], ETAGS[css].as_str());
        assert_eq!(body(resp).await, ASSETS[css].text);

        // Edited on disk: a new tag, so the browser's copy is replaced.
        let mut ask = HeaderMap::new();
        ask.insert(header::IF_NONE_MATCH, HeaderValue::from_str(&tag).unwrap());
        assert_eq!(
            serve(Some(&dir), main, &ask).await.status(),
            StatusCode::NOT_MODIFIED
        );
        std::fs::write(dir.join("js/main.js"), "console.log('edited');\n").unwrap();
        let resp = serve(Some(&dir), main, &ask).await;
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(body(resp).await, "console.log('edited');\n");

        // The page names no build: every file comes from the folder, asked for again
        // every time. Missing from the folder, the page as written.
        let index = ASSETS.iter().position(|a| a.path == "index.html").unwrap();
        let resp = serve(Some(&dir), index, &HeaderMap::new()).await;
        assert_eq!(resp.headers()[header::CACHE_CONTROL], "no-cache");
        assert_eq!(body(resp).await, ASSETS[index].text);
        std::fs::write(dir.join("index.html"), "<script type=\"module\" src=\"/js/main.js\"></script>\n").unwrap();
        let resp = serve(Some(&dir), index, &HeaderMap::new()).await;
        assert_eq!(body(resp).await, "<script type=\"module\" src=\"/js/main.js\"></script>\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_build_serves_app_css_with_its_sheets_joined_in_their_layers() {
        let app = ASSETS.iter().find(|a| a.path == "app.css").unwrap().text;
        let joined = &KEPT_FILES[ASSETS.iter().position(|a| a.path == "app.css").unwrap()].0;
        assert_eq!(joined.as_ref(), join_sheets(app));
        let imports = |css: &str| css.lines().any(|l| l.trim_start().starts_with("@import"));
        assert!(!imports(joined), "every sheet is joined");
        // The order of the layers, declared before any of them.
        let order = app.lines().find(|l| l.starts_with("@layer ") && l.ends_with(';')).expect("app.css orders the layers");
        assert!(joined.find(order).unwrap() < joined.find(" {\n").unwrap());
        // Each sheet whole, in the layer app.css puts it in, in the same order.
        let mut at = 0;
        let mut sheets = 0;
        for part in app.split("@import url(\"").skip(1) {
            let (path, rest) = part.split_once("\") layer(").unwrap();
            let layer = &rest[..rest.find(')').unwrap()];
            let text = ASSETS.iter().find(|a| a.path == path).unwrap().text;
            // Joined, an import would come after other rules and be ignored, and a
            // relative url() would be read from app.css's folder.
            assert!(!imports(text), "{path} imports a sheet");
            assert!(
                text.split("url(").skip(1).all(|u| u.trim_start_matches(['"', '\'']).starts_with("data:")),
                "{path} has a url() that isn't data:"
            );
            let block = format!("@layer {layer} {{\n{text}\n}}\n");
            at += joined[at..].find(&block).unwrap_or_else(|| panic!("{path} in layer {layer}, in order"));
            at += block.len();
            sheets += 1;
        }
        assert!(sheets > 40, "the sheets were found ({sheets})");
        // The plain address serves app.css as written, for --web-dir and older pages.
        assert_ne!(joined.as_ref(), app);
    }

    #[test]
    fn a_phone_finds_every_icon_of_the_home_screen() {
        /// Width and height of a PNG, from its header.
        fn size(png: &[u8]) -> (u32, u32) {
            assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
            let number = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().unwrap());
            (number(16), number(20))
        }
        let file = |path: &str| PHONE.iter().find(|f| f.0 == path).unwrap_or_else(|| panic!("{path} is served")).1;
        let mut on_disk = BTreeSet::new();
        files_with(&web_dir().join("icons"), "png", &mut on_disk);
        assert_eq!(on_disk.len(), PHONE.len() - 1, "every icon is served: {on_disk:?}");
        for path in &on_disk {
            file(path);
        }
        assert!(INDEX.contains(r#"<link rel="manifest" href="/manifest.webmanifest">"#));
        assert!(INDEX.contains(r#"<link rel="apple-touch-icon" href="/icons/apple-touch-icon.png">"#));
        assert_eq!(size(file("icons/apple-touch-icon.png")), (180, 180));
        let manifest: serde_json::Value = serde_json::from_slice(file("manifest.webmanifest")).unwrap();
        let icons = manifest["icons"].as_array().unwrap();
        assert_eq!(icons.len(), 3);
        for icon in icons {
            let (w, h) = size(file(icon["src"].as_str().unwrap().trim_start_matches('/')));
            assert_eq!(icon["sizes"], format!("{w}x{h}"), "{icon}");
        }
    }

    #[test]
    fn the_page_names_the_build_for_every_file_it_loads() {
        assert_eq!(BUILD.len(), 16);
        assert!(BUILD.chars().all(|c| c.is_ascii_hexdigit()));
        let prefix = format!("/v/{}/", *BUILD);
        for file in ["app.css", "js/main.js", "icon.svg"] {
            assert!(INDEX.contains(&format!("\"{prefix}{file}\"")), "index.html loads {file} from the build");
        }
        // No file of the website by its own path is left, and the inline scripts,
        // which the policy allows by their hashes, are as written.
        for a in ASSETS.iter().filter(|a| a.path != "index.html") {
            for attribute in ["href", "src"] {
                assert!(!INDEX.contains(&format!("{attribute}=\"/{}\"", a.path)), "{attribute} of {}", a.path);
            }
        }
        let original = ASSETS.iter().find(|a| a.path == "index.html").unwrap().text;
        assert_eq!(
            crate::request_checks::inline_script_hashes(INDEX.as_bytes()),
            crate::request_checks::inline_script_hashes(original.as_bytes())
        );
        // Another page: only the files of the website change.
        assert_eq!(
            with_build(r#"<link href="/app.css"><img src="/icon.svg"><a href="/api/status">"#, "b"),
            r#"<link href="/v/b/app.css"><img src="/v/b/icon.svg"><a href="/api/status">"#
        );
    }
}
