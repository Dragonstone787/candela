//! The benchmark on Mesa's CPU device (lavapipe), when this machine has it;
//! skipped otherwise. Only lavapipe's driver is loaded (`VK_DRIVER_FILES`), so
//! no graphics card is touched.

use candela_gputest::bench::{self, Event, Part, Start};
use candela_gputest::matching::CardIdentity;
use candela_gputest::protocol::{EXIT_OK, EXIT_UNSTABLE, FailKind};
use std::io::Write;

const LAVAPIPE: &[&str] = &["/usr/share/vulkan/icd.d/lvp_icd.json", "/usr/local/share/vulkan/icd.d/lvp_icd.json", "/etc/vulkan/icd.d/lvp_icd.json"];

/// A whole run of the small plan; `stop`: the service goes away at once.
fn run(spoil: Option<Part>, stop: bool) -> (i32, Vec<Event>) {
    let (reader, mut to) = std::io::pipe().unwrap();
    let start = Start { card: CardIdentity::default(), cpu: true, spoil };
    writeln!(to, "{}", serde_json::to_string(&start).unwrap()).unwrap();
    let kept = (!stop).then_some(to);
    let mut out = Vec::new();
    let code = bench::serve(std::io::BufReader::new(reader), &mut out);
    drop(kept);
    let events = String::from_utf8(out).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    (code, events)
}

#[test]
fn the_benchmark_measures_every_part_and_catches_a_wrong_bit() {
    let Some(icd) = LAVAPIPE.iter().find(|p| std::path::Path::new(p).exists()) else {
        eprintln!("skipped: no lavapipe");
        return;
    };
    // SAFETY: the only test in this binary, before any thread starts.
    unsafe {
        std::env::set_var("VK_DRIVER_FILES", icd);
        std::env::set_var("VK_ICD_FILENAMES", icd);
    }

    let (code, events) = run(None, false);
    if let Some(Event::Failed { message, .. }) = events.first()
        && message.contains("Vulkan loader")
    {
        eprintln!("skipped: {message}");
        return;
    }
    let Some(Event::Ready { parts, no_rays, .. }) = events.first() else { panic!("{events:?}") };
    assert_eq!(code, EXIT_OK, "{:?}", events.last());
    assert_eq!(parts.contains(&Part::Rays), no_rays.is_none());
    let values: Vec<(Part, f64)> = events.iter().filter_map(|e| if let Event::Part { part, value, .. } = e { Some((*part, *value)) } else { None }).collect();
    assert_eq!(values.iter().map(|v| v.0).collect::<Vec<_>>(), *parts, "every part, in order");
    assert!(bench::score(&values).is_some_and(|s| s > 0.0), "{values:?}");
    assert_eq!(events.last(), Some(&Event::Done { stopped: false }));

    // One wrong bit in any part: no result.
    for part in parts {
        let (code, events) = run(Some(*part), false);
        assert_eq!(code, EXIT_UNSTABLE, "a wrong bit in {part:?} went unseen: {events:?}");
        assert!(matches!(events.last(), Some(Event::Failed { kind: FailKind::WrongResults, .. })), "{events:?}");
    }

    // Without the service it stops.
    let (code, events) = run(None, true);
    assert_eq!((code, events.last()), (EXIT_OK, Some(&Event::Done { stopped: true })));
}
