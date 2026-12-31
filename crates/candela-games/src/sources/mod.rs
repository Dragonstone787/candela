//! The kinds of user adapters, built from checked definitions.

mod file;
mod http_poll;
mod http_push;
mod memory;
mod pipboy;
pub(crate) mod rights;
mod script;
#[cfg(windows)]
mod job;
#[cfg(test)]
mod samples;
mod tcp;
mod udp;

use crate::GameContext;
use crate::core::AdapterCore;
use crate::def::{AdapterDef, Transport};
use crate::rules::RuleEngine;
use candela_core::GameSource;
use std::sync::Arc;

/// Builds the source for an enabled adapter. Push adapters get their inbox in
/// `ctx.push`. Nothing is started here: UDP adapters bind, file adapters open
/// their file, `tcp_json` and `pipboy` adapters connect and script adapters start their program on their first poll
/// (scripts not at all while Candela has administrator rights, see `rights.rs`).
pub(crate) fn build(def: AdapterDef, ctx: &GameContext) -> Box<dyn GameSource> {
    let mut core = AdapterCore::new(
        def.id.clone(),
        def.name,
        RuleEngine::new(def.rules),
        def.stale,
        def.process,
        Arc::clone(&ctx.processes),
    );
    match def.transport {
        Transport::HttpPoll {
            urls,
            interval,
            timeout,
        } => Box::new(http_poll::HttpPollSource::new(core, urls, interval, timeout)),
        Transport::HttpPush { token } => {
            if token.as_deref() == Some(crate::tokens::WELL_KNOWN) {
                core.diag.log(format!(
                    "this adapter's token is \"{}\", the one every example used to have, so any \
                     program that knows Candela can push to it: remove `token` from the adapter \
                     file to get a random one, and put that into the game's configuration",
                    crate::tokens::WELL_KNOWN
                ));
            }
            let inbox = ctx.push.register(&def.id, token);
            Box::new(http_push::HttpPushSource::new(core, inbox))
        }
        Transport::UdpJson { bind } => Box::new(udp::UdpSource::new(core, bind, udp::Format::Json)),
        Transport::UdpBinary { bind, packets } => {
            Box::new(udp::UdpSource::new(core, bind, udp::Format::Binary { packets }))
        }
        Transport::SharedMemory { maps, interval } => Box::new(memory::MemorySource::new(core, maps, interval)),
        Transport::Pipboy { connect } => Box::new(pipboy::PipboySource::new(core, connect)),
        Transport::TcpJson { connect } => Box::new(tcp::TcpSource::new(core, connect)),
        Transport::File { paths, lines, steam_app } => Box::new(file::FileSource::new(
            core,
            file::Files { paths, base: ctx.adapters_dir.clone(), steam_app, steam_roots: ctx.steam_roots },
            lines,
            rights::refuse_links(),
        )),
        Transport::Script(spec) => Box::new(script::ScriptSource::new(
            core,
            spec,
            ctx.adapters_dir.clone(),
            rights::elevated(),
        )),
    }
}
