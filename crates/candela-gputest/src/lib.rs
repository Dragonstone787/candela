//! Candela's GPU stability test, stage 1: finds an unstable undervolt (or
//! overclock) by the wrong results it causes before it crashes, with loads shaped
//! like games, and records where on its curve the card was. It **writes nothing
//! to the card**: no clocks, voltages, power limits, fans or locks, no watchdog or
//! reset settings, no resets (description section 11; [`vk::ALLOWED`] lists
//! every Vulkan call it makes, and a test below checks the rest of its code).
//!
//! Written from `docs/protocols/gpu-stability-testing.md` ("the description")
//! and Candela's own code, clean-room.
//!
//! - [`kernel`], [`check`]: the self-checking load's arithmetic and the checker:
//!   integer chains that can't lose a difference, checked bit for bit against
//!   the CPU, float chains checked against the card's own reference, two copies
//!   of every job on different compute units, every result of every dispatch
//!   compared, the memory pattern read back.
//! - [`shader`], [`spirv`]: the compute shader, assembled as SPIR-V by Rust code
//!   at run time (no shader compiler, no file).
//! - [`power`]: the full-power load, a second compute shader that takes the card
//!   to its power limit, in several mixes, checked the same way.
//! - [`scene`], [`scene_shader`], [`render`]: the rendered load (the graphics
//!   pipeline: many textured triangles, depth test, blending, two render
//!   targets) and the ray-traced one (ray queries through acceleration
//!   structures, where the card has them), every picture checked bit for bit
//!   on the card against the card's own reference.
//! - [`vk`], [`engine`]: Vulkan compute through the loader opened at run time;
//!   short dispatches far below the watchdogs, bounded waits.
//! - [`pattern`]: the steps (frame-paced at 60, 144 and 240 fps with work that
//!   varies from frame to frame, spikes, loading-screen pauses, medium and heavy
//!   load, bursts after idle, memory traffic) and the presets.
//! - [`bench`]: the benchmark: fixed work with shaders of its own, measured.
//! - [`worker`], [`protocol`]: the load runs in a process of its own (`candela
//!   gpu-test-worker`) that the service drives with JSON lines.
//! - [`coverage`]: time spent per clock × voltage bin and where errors happened.
//! - [`journal`]: what a run did, written before each step, so a crash leaves
//!   the step that ran marked unstable.
//! - [`logs`], [`watch`]: driver resets in the kernel log, NVML's Xid events and
//!   Windows' System log.
//! - [`matching`]: the Vulkan device that is Candela's card, or a refusal.
//! - [`sysfs`]: AMD and Intel readings on Linux.

pub mod bench;
pub mod check;
pub mod coverage;
pub mod engine;
pub mod journal;
pub mod kernel;
pub mod logs;
pub mod matching;
pub mod pattern;
pub mod power;
pub mod protocol;
pub mod render;
pub mod rng;
pub mod scene;
pub mod scene_shader;
pub mod shader;
pub mod spirv;
pub mod sysfs;
pub mod vk;
pub mod watch;
pub mod worker;

#[cfg(test)]
mod tests {
    /// Stage 1 writes nothing to a card (description 11): no file is written
    /// (`sysfs.rs` only reads), no NVML setter, reset or lock is called, no
    /// driver tool or watchdog setting is touched, and the only program started
    /// is `journalctl`, to read. The Vulkan calls have their own allow-list
    /// (`vk::ALLOWED`, tested in `vk.rs`).
    #[test]
    fn nothing_in_the_crate_writes_to_a_card() {
        let files = [
            include_str!("bench.rs"),
            include_str!("bench/shader.rs"),
            include_str!("check.rs"),
            include_str!("coverage.rs"),
            include_str!("engine.rs"),
            include_str!("journal.rs"),
            include_str!("kernel.rs"),
            include_str!("logs.rs"),
            include_str!("matching.rs"),
            include_str!("pattern.rs"),
            include_str!("power.rs"),
            include_str!("protocol.rs"),
            include_str!("render.rs"),
            include_str!("rng.rs"),
            include_str!("scene.rs"),
            include_str!("scene_shader.rs"),
            include_str!("shader.rs"),
            include_str!("spirv.rs"),
            include_str!("sysfs.rs"),
            include_str!("vk.rs"),
            include_str!("watch.rs"),
            include_str!("worker.rs"),
        ];
        let forbidden = [
            "fs::write",
            "File::create",
            "OpenOptions",
            "remove_file",
            "create_dir",
            "nvmlDeviceSet",
            "nvmlDeviceReset",
            "nvidia-smi",
            "lockup_timeout",
            "gpu_recovery",
            "TdrDelay",
            "TdrLevel",
        ];
        for text in files {
            let code: String = text
                .split("#[cfg(test)]")
                .next()
                .unwrap()
                .lines()
                .filter(|l| !l.trim_start().starts_with("//"))
                .collect::<Vec<_>>()
                .join("\n");
            for f in forbidden {
                assert!(!code.contains(f), "{f} in the crate's code");
            }
            // No setter, reset or clear method is called (NVML's are
            // `set_power_management_limit`, `set_gpu_locked_clocks`, ...; a field
            // such as Vulkan's `set_layout` is no call).
            for prefix in [".set_", ".reset", ".clear_"] {
                for (i, _) in code.match_indices(prefix) {
                    let name: String = code[i + 1..].chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
                    let after = code[i + 1 + name.len()..].trim_start();
                    assert!(!after.starts_with('('), "{name}() is called in the crate's code");
                }
            }
            for (i, _) in code.match_indices("Command::new(") {
                assert!(
                    code[i..].starts_with("Command::new(\"journalctl\")"),
                    "a program other than journalctl is started"
                );
            }
        }
    }
}
