//! Windows: the current media session from the system media transport controls
//! (`GlobalSystemMediaTransportControlsSessionManager`, Windows 10 1809 and
//! later). Windows calls back when the current session changes and when its song
//! (title, artist, cover) or playback state does; the watcher thread sleeps in
//! between.

use super::{CoverArt, KEEP_FRESH, MAX_ART, MediaCommand, MediaSink, NOT_TAKEN, NOTHING_PLAYS, NowPlaying, Shared, Wake};
use crate::backend::wasapi::Com;
use std::sync::Arc;
use std::time::Duration;
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionMediaProperties as Properties,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
};
use windows::Storage::Streams::{Buffer, DataReader, InputStreamOptions};

/// After a change, wait this long for the rest of it (a new song changes the
/// title, then the artist, then the playback state) before reading.
const SETTLE: Duration = Duration::from_millis(100);
/// After a failure, try again this much later.
const RETRY: Duration = Duration::from_secs(10);
/// A cover of unknown size is read this much at a time.
const ART_PIECE: u32 = 64 * 1024;

/// The current session, with our change handlers on it; they are removed when
/// this is dropped.
struct Watched {
    session: Session,
    props: i64,
    playback: i64,
}

impl Watched {
    fn new(session: Session, shared: &Arc<Shared>) -> windows::core::Result<Self> {
        let (a, b) = (Arc::clone(shared), Arc::clone(shared));
        // Called on system threads: only wake the watcher.
        let props = session.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
            a.notify();
            Ok(())
        }))?;
        let playback = match session.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
            b.notify();
            Ok(())
        })) {
            Ok(token) => token,
            Err(e) => {
                let _ = session.RemoveMediaPropertiesChanged(props);
                return Err(e);
            }
        };
        Ok(Self {
            session,
            props,
            playback,
        })
    }
}

impl Drop for Watched {
    fn drop(&mut self) {
        let _ = self.session.RemoveMediaPropertiesChanged(self.props);
        let _ = self.session.RemovePlaybackInfoChanged(self.playback);
    }
}

/// What the session plays.
fn read(session: &Session) -> windows::core::Result<NowPlaying> {
    let props = session.TryGetMediaPropertiesAsync()?.join()?;
    let playing = session.GetPlaybackInfo()?.PlaybackStatus()? == PlaybackStatus::Playing;
    Ok(NowPlaying {
        title: super::text(&props.Title()?.to_string_lossy()),
        artist: super::text(&props.Artist()?.to_string_lossy()),
        playing,
        app: session
            .SourceAppUserModelId()
            .map(|s| super::text(&s.to_string_lossy()))
            .unwrap_or_default(),
        art: cover(&props),
    })
}

/// The cover the app gives (album art: `Thumbnail`, a stream reference), if any,
/// up to [`MAX_ART`] bytes. Read only when Windows says something changed; never
/// fetched from anywhere but the app's own session.
fn cover(props: &Properties) -> Option<Arc<CoverArt>> {
    let stream = props.Thumbnail().ok()?.OpenReadAsync().ok()?.join().ok()?;
    // Some apps (browsers) don't say how large it is: then it is read in pieces
    // until it ends.
    let size = stream.Size().unwrap_or(0);
    if size > MAX_ART as u64 {
        return None;
    }
    let piece = if size > 0 { size as u32 } else { ART_PIECE };
    let mut bytes = Vec::with_capacity(piece as usize);
    loop {
        let buffer = Buffer::Create(piece).ok()?;
        let read = stream
            .ReadAsync(&buffer, piece, InputStreamOptions::Partial)
            .ok()?
            .join()
            .ok()?;
        let n = read.Length().ok()? as usize;
        if n == 0 {
            break;
        }
        let at = bytes.len();
        if at + n > MAX_ART {
            return None;
        }
        bytes.resize(at + n, 0);
        DataReader::FromBuffer(&read).ok()?.ReadBytes(&mut bytes[at..]).ok()?;
        if size > 0 && bytes.len() as u64 >= size {
            break;
        }
    }
    (!bytes.is_empty()).then(|| Arc::new(CoverArt::Encoded(bytes)))
}

/// Does `command` in the current session, as the media keys would.
pub(super) fn command(command: MediaCommand) -> Result<(), String> {
    let _com = Com::init();
    let done = (|| -> windows::core::Result<Option<bool>> {
        let manager = Manager::RequestAsync()?.join()?;
        // No session is an error here.
        let Ok(session) = manager.GetCurrentSession() else {
            return Ok(None);
        };
        let asked = match command {
            MediaCommand::PlayPause => session.TryTogglePlayPauseAsync()?,
            MediaCommand::Next => session.TrySkipNextAsync()?,
            MediaCommand::Previous => session.TrySkipPreviousAsync()?,
        };
        asked.join().map(Some)
    })();
    match done {
        Ok(Some(true)) => Ok(()),
        Ok(Some(false)) => Err(NOT_TAKEN.into()),
        Ok(None) => Err(NOTHING_PLAYS.into()),
        Err(e) => Err(e.message()),
    }
}

/// Watches until stopped, starting over after failures.
pub(super) fn run(shared: &Arc<Shared>, sink: &mut MediaSink) {
    let _com = Com::init();
    while !shared.stopped() {
        match watch(shared, sink) {
            Ok(()) => return,
            Err(e) => {
                shared.failed(format!("reading the media session: {e}"));
                sink(None);
                if shared.wait(RETRY) == Wake::Stop {
                    return;
                }
            }
        }
    }
}

/// Watches the current session; returns `Ok` once asked to stop.
fn watch(shared: &Arc<Shared>, sink: &mut MediaSink) -> windows::core::Result<()> {
    let manager = Manager::RequestAsync()?.join()?;
    let s = Arc::clone(shared);
    let token = manager.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
        s.notify();
        Ok(())
    }))?;
    let result = follow(&manager, shared, sink);
    let _ = manager.RemoveCurrentSessionChanged(token);
    result
}

fn follow(
    manager: &Manager,
    shared: &Arc<Shared>,
    sink: &mut MediaSink,
) -> windows::core::Result<()> {
    let mut watched: Option<Watched> = None;
    let mut last: Option<NowPlaying> = None;
    loop {
        // No session (nothing has played since the apps started) is an error here.
        let session = manager.GetCurrentSession().ok();
        if session.as_ref() != watched.as_ref().map(|w| &w.session) {
            watched = None;
            if let Some(session) = &session {
                watched = Some(Watched::new(session.clone(), shared)?);
            }
        }
        // A session that is closing can fail to answer: it counts as none.
        let now = session
            .as_ref()
            .and_then(|s| read(s).ok())
            .unwrap_or_default();
        if last.as_ref() != Some(&now) {
            shared.set_now(session.is_some().then(|| now.clone()));
            sink(Some(&now));
            last = Some(now);
        }
        // Sleep until Windows says something changed; meanwhile only hand out the
        // same again now and then.
        loop {
            match shared.wait(KEEP_FRESH) {
                Wake::Stop => return Ok(()),
                Wake::Changed => break,
                Wake::Timeout => {
                    if let Some(now) = &last {
                        sink(Some(now));
                    }
                }
            }
        }
        std::thread::sleep(SETTLE);
    }
}
