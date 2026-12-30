use crate::layout::{Ligature, Ligatures};
use crate::moves::{result, tidy};
use crate::pe::checksum;
use crate::places::{PLACES, by_code, by_scan};
use crate::sample::{colemak, dvorak, german, us, us_international};
use crate::*;
use std::collections::BTreeSet;

const ABOUT: About = About { file: "cdltest1.dll", title: "US with German letters", version: [0, 1, 19, 25] };

fn text(s: &str) -> Typed {
    Typed::Text(s.into())
}

/// What the key at a place types alone.
fn plain(layout: &Layout, code: &str) -> Typed {
    layout.legend(by_code(code).unwrap().scan).unwrap().plain
}

/// A layout with every table a file can have.
fn full() -> Layout {
    let mut layout = german();
    layout.ligatures = Some(Ligatures {
        most: 3,
        row_size: 10,
        rows: vec![Ligature { key: b'X', column: 2, characters: vec![0x0061, 0x0062, 0xF000] }],
    });
    layout.kind = 4;
    layout.subkind = 2;
    layout
}

#[test]
fn places_are_listed_once_and_found_both_ways() {
    let scans: BTreeSet<u8> = PLACES.iter().map(|p| p.scan).collect();
    let codes: BTreeSet<&str> = PLACES.iter().map(|p| p.code).collect();
    assert_eq!((scans.len(), codes.len()), (PLACES.len(), PLACES.len()));
    assert_eq!(by_code("KeyZ").unwrap().scan, 0x2C);
    assert_eq!(by_scan(0x15).unwrap().code, "KeyY");
    // Shift, Enter and the space bar aren't character keys that can move.
    assert_eq!([by_scan(0x2A), by_scan(0x1C), by_scan(0x39)], [None; 3]);
}

/// Every place with a character key has one in each sample, but for those only Japanese
/// and Brazilian keyboards have; no two keys are the same.
#[test]
fn the_samples_are_whole_keyboards() {
    for layout in [us(), us_international(), colemak(), dvorak(), german()] {
        let keys: Vec<u8> = PLACES.iter().filter_map(|p| layout.key_at(p.scan)).collect();
        assert_eq!(keys.iter().collect::<BTreeSet<_>>().len(), keys.len());
        for place in PLACES.iter().filter(|p| !matches!(p.code, "IntlYen" | "IntlRo")) {
            assert_ne!(plain(&layout, place.code), Typed::Nothing, "{}", place.code);
        }
    }
}

#[test]
fn us_with_german_letters_changes_y_and_z_and_nothing_else() {
    let (us, german) = (us(), german());
    let swaps = us.letters_as(&german);
    assert_eq!(swaps, [Swap(0x15, 0x2C)]);
    let mut layout = us.clone();
    layout.swap_all(&swaps).unwrap();
    assert_eq!((plain(&layout, "KeyZ"), plain(&layout, "KeyY")), (text("y"), text("z")));
    // The shortcut goes with the letter: Windows takes it from the same key.
    assert_eq!((layout.key_at(0x2C), layout.key_at(0x15)), (Some(b'Y'), Some(b'Z')));
    // The signs stay American.
    for place in PLACES.iter().filter(|p| !matches!(p.code, "KeyY" | "KeyZ")) {
        assert_eq!(layout.legend(place.scan), us.legend(place.scan), "{}", place.code);
    }
    // And there is nothing left to do, in either direction once it is done.
    assert_eq!(layout.letters_as(&german), []);
    assert_eq!(german.letters_as(&layout), []);
}

#[test]
fn letters_go_to_their_places_whatever_the_order() {
    // Letters in a ring (A to S to D to A) and one that trades places with a sign.
    let mut other = us();
    other.swap_all(&[Swap(0x1E, 0x1F), Swap(0x1F, 0x20), Swap(0x32, 0x27)]).unwrap();
    let mut layout = us();
    layout.swap_all(&layout.letters_as(&other)).unwrap();
    for letter in b'A'..=b'Z' {
        assert_eq!(layout.place_of(letter), other.place_of(letter), "{}", letter as char);
    }
    assert_eq!(plain(&layout, "KeyM"), text(";"), "the sign took the place the M left");
}

#[test]
fn only_character_keys_move_and_no_key_gets_lost() {
    let mut layout = us();
    assert_eq!(layout.swap(Swap(0x15, 0x2A)), Err(CantMove::NotACharacterKey(0x2A)));
    assert_eq!(layout.swap(Swap(0x1C, 0x15)), Err(CantMove::NotACharacterKey(0x1C)));
    // A place this layout leaves empty.
    assert_eq!(layout.swap(Swap(0x73, 0x15)), Err(CantMove::NoKey(by_code("IntlRo").unwrap())));
    // One that can't, and none of them moves.
    assert!(layout.swap_all(&[Swap(0x15, 0x2C), Swap(0x15, 0x2A)]).is_err());
    assert_eq!(layout, us());
    let keys = |l: &Layout| {
        let mut keys = l.keys.clone();
        keys.sort_unstable();
        keys
    };
    layout.swap_all(&[Swap(0x15, 0x2C), Swap(0x2C, 0x35), Swap(0x10, 0x15), Swap(0x1E, 0x1E)]).unwrap();
    assert_eq!(keys(&layout), keys(&us()));
}

#[test]
fn the_result_says_where_each_key_came_from() {
    assert_eq!(result(&[Swap(0x15, 0x2C)]).into_iter().collect::<Vec<_>>(), [(0x15, 0x2C), (0x2C, 0x15)]);
    assert!(result(&[Swap(0x15, 0x2C), Swap(0x2C, 0x15)]).is_empty(), "changed over and back");
    assert!(result(&[Swap(0x15, 0x15)]).is_empty());
    // It agrees with the layout itself.
    let swaps = [Swap(0x15, 0x2C), Swap(0x2C, 0x35), Swap(0x10, 0x15)];
    let mut layout = us();
    layout.swap_all(&swaps).unwrap();
    let from = result(&swaps);
    for place in PLACES {
        let came = from.get(&place.scan).copied().unwrap_or(place.scan);
        assert_eq!(layout.key_at(place.scan), us().key_at(came), "{}", place.code);
    }
}

#[test]
fn tidied_swaps_end_the_same_and_dont_remember_the_way() {
    assert_eq!(tidy(&[Swap(0x2C, 0x15)]), [Swap(0x15, 0x2C)]);
    assert_eq!(tidy(&[Swap(0x2C, 0x15), Swap(0x15, 0x2C), Swap(0x10, 0x10)]), []);
    // Many ways through a handful of places, picked by a simple generator.
    let places = [0x10, 0x15, 0x1E, 0x2C, 0x32];
    let mut n = 1u32;
    let mut pick = || {
        n = n.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        places[(n >> 16) as usize % places.len()]
    };
    for len in 0..200 {
        let swaps: Vec<Swap> = (0..len % 12).map(|_| Swap(pick(), pick())).collect();
        let tidied = tidy(&swaps);
        assert_eq!(result(&tidied), result(&swaps), "{swaps:?}");
        assert!(tidied.len() < places.len(), "{tidied:?}");
        assert_eq!(tidy(&tidied), tidied);
        // Another way to the same end gives the same swaps.
        let mut longer = vec![Swap(0x10, 0x1E), Swap(0x1E, 0x10)];
        longer.extend(&swaps);
        assert_eq!(tidy(&longer), tidied);
    }
}

#[test]
fn legends_show_shift_altgr_and_accents() {
    let german = german();
    let q = german.legend(0x10).unwrap();
    assert_eq!((q.plain, q.shift, q.altgr, q.shift_altgr), (text("q"), text("Q"), text("@"), Typed::Nothing));
    let acute = german.legend(0x0D).unwrap();
    assert_eq!((acute.plain, acute.shift), (Typed::Accent('´'), Typed::Accent('`')));
    assert!(german.has_altgr() && !us().has_altgr());
    assert_eq!(us().legend(0x10).unwrap().altgr, Typed::Nothing);
    assert_eq!(us().legend(0x73), None);
    // A key that types two characters.
    assert_eq!(full().legend(0x2D).unwrap().altgr, Typed::Nothing, "the row says nothing for it");
    let mut two = full();
    let row = two.characters[0].rows.iter_mut().find(|r| r.key == b'X').unwrap();
    row.characters[2] = crate::layout::LIGATURE;
    assert_eq!(two.legend(0x2D).unwrap().altgr, text("ab"));
}

#[test]
fn accents_type_at_once_when_asked() {
    let (before, mut after) = (german(), german());
    after.accents_at_once();
    assert!(before.has_accents() && !after.has_accents());
    for place in PLACES {
        let at_once = |typed: Typed| if let Typed::Accent(accent) = typed { Typed::Text(accent.into()) } else { typed };
        let want = before.legend(place.scan).map(|l| Legend {
            plain: at_once(l.plain),
            shift: at_once(l.shift),
            altgr: at_once(l.altgr),
            shift_altgr: at_once(l.shift_altgr),
        });
        assert_eq!(after.legend(place.scan), want, "{}", place.code);
    }
    assert_eq!(plain(&after, "Equal"), text("´"));
    // The quotes of US-International, with ä on AltGr as before.
    let mut international = us_international();
    international.accents_at_once();
    assert_eq!((plain(&international, "Quote"), international.legend(0x10).unwrap().altgr), (text("'"), text("ä")));
    // Nothing to change where there are none.
    let mut us = us();
    assert!(!us.has_accents());
    us.accents_at_once();
    assert_eq!(us, crate::sample::us());
}

#[test]
fn a_written_file_reads_back_the_same() {
    let mut at_once = german();
    at_once.accents_at_once();
    for layout in [us(), german(), full(), at_once] {
        for target in [Target::X64, Target::X86] {
            let file = write(&layout, &ABOUT, target);
            assert_eq!(read(&file).as_ref(), Ok(&layout), "{target:?}");
            assert_eq!(write(&layout, &ABOUT, target), file, "the same again gives the same file");
        }
    }
    assert_ne!(write(&us(), &ABOUT, Target::X64), write(&german(), &ABOUT, Target::X64));
}

fn dword(file: &[u8], at: usize) -> usize {
    u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) as usize
}

/// Loads a file as Windows does: every section at its address, then every pointer the
/// relocations list moved from the address it asked for to `base`.
fn loaded(file: &[u8], base: u64) -> Vec<u8> {
    let header = dword(file, 0x3C);
    let wide = file[header + 4..header + 6] == [0x64, 0x86];
    let optional = header + 24;
    let size = usize::from(u16::from_le_bytes([file[header + 20], file[header + 21]]));
    let wanted = if wide { u64::from_le_bytes(file[optional + 24..optional + 32].try_into().unwrap()) } else { dword(file, optional + 28) as u64 };
    let mut memory = vec![0u8; dword(file, optional + 56)];
    memory[..0x200].copy_from_slice(&file[..0x200]);
    for i in 0..usize::from(file[header + 6]) {
        let s = optional + size + 40 * i;
        let (address, len, offset) = (dword(file, s + 12), dword(file, s + 16), dword(file, s + 20));
        memory[address..address + len].copy_from_slice(&file[offset..offset + len]);
    }
    let directory = optional + if wide { 112 } else { 96 } + 8 * 5;
    let (mut at, end) = (dword(file, directory), dword(file, directory) + dword(file, directory + 4));
    let by = base.wrapping_sub(wanted);
    while at < end {
        let (page, len) = (dword(&memory, at), dword(&memory, at + 4));
        for e in (at + 8..at + len).step_by(2) {
            let entry = u16::from_le_bytes([memory[e], memory[e + 1]]);
            let place = page + usize::from(entry & 0xFFF);
            match entry >> 12 {
                0 => {}
                3 => {
                    let moved = (dword(&memory, place) as u32).wrapping_add(by as u32);
                    memory[place..place + 4].copy_from_slice(&moved.to_le_bytes());
                }
                10 => {
                    let moved = u64::from_le_bytes(memory[place..place + 8].try_into().unwrap()).wrapping_add(by);
                    memory[place..place + 8].copy_from_slice(&moved.to_le_bytes());
                }
                other => panic!("a relocation of kind {other}"),
            }
        }
        at += len;
    }
    memory
}

#[test]
fn it_loads_anywhere_because_every_pointer_is_listed() {
    for (target, base) in [(Target::X64, 0x7FFB_1234_0000u64), (Target::X86, 0x6AB3_0000)] {
        let file = write(&full(), &ABOUT, target);
        let mut memory = loaded(&file, base);
        // Read from memory as a file whose sections lie at their addresses and whose
        // base is where it was loaded: had a pointer been left out, it would lead nowhere.
        let header = dword(&memory, 0x3C);
        let optional = header + 24;
        if target == Target::X64 {
            memory[optional + 24..optional + 32].copy_from_slice(&base.to_le_bytes());
        } else {
            memory[optional + 28..optional + 32].copy_from_slice(&(base as u32).to_le_bytes());
        }
        let size = if target == Target::X64 { 240 } else { 224 };
        for i in 0..4 {
            let s = optional + size + 40 * i;
            let address = memory[s + 12..s + 16].to_vec();
            memory[s + 20..s + 24].copy_from_slice(&address);
        }
        assert_eq!(read(&memory), Ok(full()), "{target:?}");
    }
}

#[test]
fn the_file_is_put_together_by_the_rules() {
    for target in [Target::X64, Target::X86] {
        let file = write(&full(), &ABOUT, target);
        let header = dword(&file, 0x3C);
        let optional = header + 24;
        let (section_alignment, file_alignment) = (dword(&file, optional + 32), dword(&file, optional + 36));
        assert_eq!(file.len() % file_alignment, 0);
        assert_eq!(dword(&file, optional + 64), checksum(&file, optional + 64) as usize);
        let size = usize::from(u16::from_le_bytes([file[header + 20], file[header + 21]]));
        let mut names = Vec::new();
        let mut next = section_alignment;
        for i in 0..usize::from(file[header + 6]) {
            let s = optional + size + 40 * i;
            names.push(String::from_utf8_lossy(&file[s..s + 8]).trim_end_matches('\0').to_string());
            let (len, address, stored, offset) = (dword(&file, s + 8), dword(&file, s + 12), dword(&file, s + 16), dword(&file, s + 20));
            assert_eq!((address % section_alignment, stored % file_alignment, offset % file_alignment), (0, 0, 0));
            // One after the other in memory, with no gap, and all of it inside the file.
            assert_eq!(address, next);
            next = (address + len).next_multiple_of(section_alignment);
            assert!(len <= stored && offset + stored <= file.len());
        }
        assert_eq!(names, [".text", ".data", ".rsrc", ".reloc"]);
        assert_eq!(dword(&file, optional + 56), next, "the size in memory");
        // No program of its own to start, and nothing it loads.
        assert_eq!(dword(&file, optional + 16), 0);
        let directories = optional + if target == Target::X64 { 112 } else { 96 };
        assert_eq!((dword(&file, directories + 8), dword(&file, directories + 12)), (0, 0), "imports");
    }
}

#[test]
fn its_properties_name_it() {
    let file = write(&us(), &ABOUT, Target::X64);
    for words in ["US with German letters", "cdltest1.dll", "0.1.19.25", "Candela keyboard layout"] {
        let units: Vec<u8> = words.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect();
        assert!(file.windows(units.len()).any(|w| w == units), "{words}");
    }
}

#[test]
fn a_damaged_file_is_refused_and_never_more_than_that() {
    assert_eq!(read(b""), Err(Problem::Broken("it isn't a program file")));
    assert_eq!(read(b"MZ and nothing else that would make it a program file, however long it is"), Err(Problem::Broken("it isn't a program file")));
    for target in [Target::X64, Target::X86] {
        let good = write(&full(), &ABOUT, target);
        // Cut off anywhere: the relocations and resources at the end aren't read.
        for len in 0..good.len() {
            let _ = read(&good[..len]);
        }
        // One byte wrong anywhere: an error or some layout, never a crash.
        for at in 0..good.len() {
            for wrong in [0x00, 0x01, 0x7F, 0xFF] {
                let mut bad = good.clone();
                bad[at] = wrong;
                if let Ok(layout) = read(&bad) {
                    for place in PLACES {
                        let _ = layout.legend(place.scan);
                    }
                }
            }
        }
        let header = dword(&good, 0x3C);
        let mut arm = good.clone();
        arm[header + 4..header + 6].copy_from_slice(&0xAA64u16.to_le_bytes());
        assert_eq!(read(&arm), Err(Problem::Machine(0xAA64)));
        // A function that does more than return an address.
        let mut code = good.clone();
        let start = good.windows(3).position(|w| w == if target == Target::X64 { [0x48, 0x8D, 0x05] } else { [0xB8, 0x00, 0x20] }).unwrap();
        code[start] = 0x90;
        assert_eq!(read(&code), Err(Problem::OwnCode));
        // One that uses other files, as the Japanese and Korean ones do.
        let directories = header + 24 + if target == Target::X64 { 112 } else { 96 };
        let mut imports = good.clone();
        imports[directories + 8] = 1;
        assert_eq!(read(&imports), Err(Problem::OwnCode));
    }
}
