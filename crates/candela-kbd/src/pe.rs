//! The program file around a layout's tables: taking one apart, and putting one
//! together. Only what layout files need: sections, one export and relocations.
//!
//! A pointer in a layout file is eight bytes wide, in the 32-bit files too: the kernel
//! reads both. It holds an address, counted from where the file asks to be loaded
//! ([`Image::base`]); the relocations list every one, for when it is loaded elsewhere.

use crate::read::Problem;
use crate::version_info;
use crate::write::{About, Target};

const X64: u16 = 0x8664;
const X86: u16 = 0x014C;
/// The optional header's first word: 64-bit and 32-bit.
const PE32_PLUS: u16 = 0x020B;
const PE32: u16 = 0x010B;

const BROKEN: Problem = Problem::Broken("the file ends too early");

/// A program file taken apart.
pub(crate) struct Image<'a> {
    file: &'a [u8],
    base: u64,
    wide: bool,
    /// The address of the export table, 0 for none.
    exports: u32,
    /// Whether it uses functions of other files.
    imports: bool,
    sections: Vec<Section>,
}

/// Where a part of the file belongs in memory.
struct Section {
    address: u32,
    /// Its place and length in the file.
    offset: usize,
    len: usize,
}

fn word(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at.checked_add(2)?)?.try_into().ok()?))
}

fn dword(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

fn qword(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at.checked_add(8)?)?.try_into().ok()?))
}

impl<'a> Image<'a> {
    pub fn parse(file: &'a [u8]) -> Result<Image<'a>, Problem> {
        if file.get(..2) != Some(b"MZ") {
            return Err(Problem::Broken("it isn't a program file"));
        }
        let header = dword(file, 0x3C).ok_or(BROKEN)? as usize;
        if file.get(header..header.saturating_add(4)) != Some(b"PE\0\0") {
            return Err(Problem::Broken("it isn't a program file"));
        }
        // The file's header (20 bytes) and the optional one after it. `header` lies inside
        // the file, so adding to it can't overflow.
        let machine = word(file, header + 4).ok_or(BROKEN)?;
        let count = usize::from(word(file, header + 6).ok_or(BROKEN)?);
        let size = usize::from(word(file, header + 20).ok_or(BROKEN)?);
        let optional = header + 24;
        let magic = word(file, optional).ok_or(BROKEN)?;
        let wide = match (machine, magic) {
            (X64, PE32_PLUS) => true,
            (X86, PE32) => false,
            (X64 | X86, _) => return Err(Problem::Broken("its headers don't fit together")),
            (other, _) => return Err(Problem::Machine(other)),
        };
        let (base, directories) = if wide {
            (qword(file, optional + 24).ok_or(BROKEN)?, optional + 112)
        } else {
            (u64::from(dword(file, optional + 28).ok_or(BROKEN)?), optional + 96)
        };
        let exports = dword(file, directories).ok_or(BROKEN)?;
        let imports = dword(file, directories + 8).ok_or(BROKEN)? != 0;
        let mut sections = Vec::new();
        for i in 0..count {
            let at = optional + size + 40 * i;
            let address = dword(file, at + 12).ok_or(BROKEN)?;
            let len = dword(file, at + 16).ok_or(BROKEN)? as usize;
            let offset = dword(file, at + 20).ok_or(BROKEN)? as usize;
            sections.push(Section { address, offset, len });
        }
        Ok(Image { file, base, wide, exports, imports, sections })
    }

    /// `len` bytes at an address in memory (counted from the base).
    pub fn bytes(&self, address: u32, len: usize) -> Result<&'a [u8], Problem> {
        for s in &self.sections {
            let Some(into) = address.checked_sub(s.address) else { continue };
            let into = into as usize;
            if into < s.len {
                if len > s.len - into {
                    return Err(BROKEN);
                }
                let start = s.offset.checked_add(into).ok_or(BROKEN)?;
                let end = start.checked_add(len).ok_or(BROKEN)?;
                return self.file.get(start..end).ok_or(BROKEN);
            }
        }
        Err(Problem::Broken("a pointer leads out of the file"))
    }

    pub fn u8(&self, address: u32) -> Result<u8, Problem> {
        Ok(self.bytes(address, 1)?[0])
    }

    pub fn u16(&self, address: u32) -> Result<u16, Problem> {
        word(self.bytes(address, 2)?, 0).ok_or(BROKEN)
    }

    pub fn u32(&self, address: u32) -> Result<u32, Problem> {
        dword(self.bytes(address, 4)?, 0).ok_or(BROKEN)
    }

    /// The pointer at an address: where it leads, counted from the base, or `None` for a
    /// null pointer.
    pub fn pointer(&self, address: u32) -> Result<Option<u32>, Problem> {
        let to = qword(self.bytes(address, 8)?, 0).ok_or(BROKEN)?;
        if to == 0 {
            return Ok(None);
        }
        let to = to.checked_sub(self.base).and_then(|to| u32::try_from(to).ok());
        Ok(Some(to.ok_or(Problem::Broken("a pointer leads out of the file"))?))
    }

    /// Where the layout's tables are: what the file's one function returns. Windows
    /// calls it; here its code is read instead, and it only counts when all it does is
    /// return a fixed address. A file with more functions than this one (Japanese and
    /// Korean) does part of its work in them.
    pub fn tables(&self) -> Result<u32, Problem> {
        if self.exports == 0 {
            return Err(Problem::Broken("it has no layout in it"));
        }
        let first = self.u32(self.exports.saturating_add(16))?;
        let count = self.u32(self.exports.saturating_add(20))?;
        let functions = self.u32(self.exports.saturating_add(28))?;
        // Windows asks for the function with the number 1.
        let index = 1u32.checked_sub(first).filter(|i| *i < count);
        let index = index.ok_or(Problem::Broken("it has no layout in it"))?;
        if count > 1 || self.imports {
            return Err(Problem::OwnCode);
        }
        let function = self.u32(functions.saturating_add(4 * index))?;
        if self.wide {
            // lea rax, [rip + n]; ret
            let code = self.bytes(function, 8)?;
            if code[..3] != [0x48, 0x8D, 0x05] || code[7] != 0xC3 {
                return Err(Problem::OwnCode);
            }
            let ahead = i32::from_le_bytes([code[3], code[4], code[5], code[6]]);
            let to = i64::from(function) + 7 + i64::from(ahead);
            u32::try_from(to).map_err(|_| Problem::Broken("a pointer leads out of the file"))
        } else {
            // mov eax, n; cdq; ret: a pointer is eight bytes wide here too.
            let code = self.bytes(function, 7)?;
            if code[0] != 0xB8 || code[5..] != [0x99, 0xC3] {
                return Err(Problem::OwnCode);
            }
            let to = u64::from(u32::from_le_bytes([code[1], code[2], code[3], code[4]]));
            let to = to.checked_sub(self.base).and_then(|to| u32::try_from(to).ok());
            to.ok_or(Problem::Broken("a pointer leads out of the file"))
        }
    }
}

/// The bytes of the data section, with the pointers in it still to be filled in: where
/// each is, and where in the section it leads.
#[derive(Default)]
pub(crate) struct Data {
    bytes: Vec<u8>,
    pointers: Vec<(usize, usize)>,
}

impl Data {
    /// Room for `len` bytes, zeroed, at the next multiple of `align`: its place.
    pub fn reserve(&mut self, len: usize, align: usize) -> usize {
        let at = self.bytes.len().next_multiple_of(align);
        self.bytes.resize(at + len, 0);
        at
    }

    pub fn put(&mut self, at: usize, bytes: &[u8]) {
        self.bytes[at..at + bytes.len()].copy_from_slice(bytes);
    }

    pub fn put_words(&mut self, at: usize, words: &[u16]) {
        for (i, w) in words.iter().enumerate() {
            self.put(at + 2 * i, &w.to_le_bytes());
        }
    }

    /// A pointer at `at` to the place `to`.
    pub fn point(&mut self, at: usize, to: usize) {
        self.pointers.push((at, to));
    }

    /// A text with its closing zero: its place.
    pub fn text(&mut self, text: &[u16]) -> usize {
        let at = self.reserve(2 * (text.len() + 1), 2);
        self.put_words(at, text);
        at
    }
}

const FILE_ALIGNMENT: usize = 0x200;
const SECTION_ALIGNMENT: usize = 0x1000;

// What a section is: code to run, or data that is only read (and, for the relocations,
// thrown away after loading).
const CODE: u32 = 0x6000_0020;
const DATA: u32 = 0x4000_0040;
const DISCARDABLE: u32 = 0x4200_0040;

/// Puts a layout file together around `data`, whose first bytes are the layout's tables.
pub(crate) fn build(mut data: Data, about: &About, target: Target) -> Vec<u8> {
    let wide = target == Target::X64;
    let base: u64 = if wide { 0x1_8000_0000 } else { 0x1000_0000 };
    let code_at = SECTION_ALIGNMENT;
    let data_at = code_at + SECTION_ALIGNMENT;

    // The export table, with one function: number 1, `KbdLayerDescriptor`.
    let exports = data.reserve(40, 4);
    let functions = data.reserve(4, 4);
    let names = data.reserve(4, 4);
    let numbers = data.reserve(2, 2);
    let file_name = data.reserve(about.file.len() + 1, 1);
    data.put(file_name, about.file.as_bytes());
    const FUNCTION: &[u8] = b"KbdLayerDescriptor";
    let function_name = data.reserve(FUNCTION.len() + 1, 1);
    data.put(function_name, FUNCTION);
    let exports_len = data.bytes.len() - exports;
    let address = |at: usize| ((data_at + at) as u32).to_le_bytes();
    data.put(exports + 12, &address(file_name));
    for one in [16, 20, 24] {
        // The first number, how many functions, how many names.
        data.put(exports + one, &1u32.to_le_bytes());
    }
    data.put(exports + 28, &address(functions));
    data.put(exports + 32, &address(names));
    data.put(exports + 36, &address(numbers));
    data.put(functions, &(code_at as u32).to_le_bytes());
    data.put(names, &address(function_name));

    // Pointers hold the address the file asks for, and each is listed for moving.
    let mut moved: Vec<(usize, u16)> = Vec::new();
    // Eight bytes, or the low half of eight: a 32-bit program moves 32 bits.
    let kind: u16 = if wide { 10 } else { 3 };
    for (at, to) in std::mem::take(&mut data.pointers) {
        data.put(at, &(base + (data_at + to) as u64).to_le_bytes());
        moved.push((data_at + at, kind));
    }

    // The function: it returns the address of the tables, the data's first byte.
    let code: Vec<u8> = if wide {
        let ahead = (data_at - code_at - 7) as u32;
        [&[0x48, 0x8D, 0x05][..], &ahead.to_le_bytes(), &[0xC3]].concat()
    } else {
        moved.push((code_at + 1, kind));
        [&[0xB8][..], &(base as u32 + data_at as u32).to_le_bytes(), &[0x99, 0xC3]].concat()
    };

    let resources_at = data_at + data.bytes.len().next_multiple_of(SECTION_ALIGNMENT);
    let resources = version_info::section(about, resources_at as u32);
    let moves_at = resources_at + resources.len().next_multiple_of(SECTION_ALIGNMENT);
    let moves = relocations(moved);
    let sections: [(&[u8; 8], usize, &[u8], u32); 4] = [
        (b".text\0\0\0", code_at, &code, CODE),
        (b".data\0\0\0", data_at, &data.bytes, DATA),
        (b".rsrc\0\0\0", resources_at, &resources, DATA),
        (b".reloc\0\0", moves_at, &moves, DISCARDABLE),
    ];

    let optional_len: usize = if wide { 240 } else { 224 };
    const HEADER: usize = 0x40;
    let headers_len = HEADER + 24 + optional_len + 40 * sections.len();
    let headers_len = headers_len.next_multiple_of(FILE_ALIGNMENT);
    let mut file = vec![0u8; headers_len];
    let put16 = |file: &mut Vec<u8>, at: usize, v: u16| file[at..at + 2].copy_from_slice(&v.to_le_bytes());
    let put32 = |file: &mut Vec<u8>, at: usize, v: u32| file[at..at + 4].copy_from_slice(&v.to_le_bytes());
    let put64 = |file: &mut Vec<u8>, at: usize, v: u64| file[at..at + 8].copy_from_slice(&v.to_le_bytes());

    file[..2].copy_from_slice(b"MZ");
    put32(&mut file, 0x3C, HEADER as u32);
    file[HEADER..HEADER + 4].copy_from_slice(b"PE\0\0");
    let h = HEADER + 4;
    put16(&mut file, h, if wide { X64 } else { X86 });
    put16(&mut file, h + 2, sections.len() as u16);
    // Where the time of the build goes: the contents' own number, so the same layout
    // always gives the same file.
    put32(&mut file, h + 4, fingerprint(&data.bytes));
    put16(&mut file, h + 16, optional_len as u16);
    // A library that runs, and either knows long addresses or is a 32-bit one.
    put16(&mut file, h + 18, if wide { 0x2022 } else { 0x2102 });

    let o = h + 20;
    let padded = |len: usize| len.next_multiple_of(FILE_ALIGNMENT);
    put16(&mut file, o, if wide { PE32_PLUS } else { PE32 });
    file[o + 2] = 14;
    put32(&mut file, o + 4, padded(code.len()) as u32);
    let read_only = padded(data.bytes.len()) + padded(resources.len()) + padded(moves.len());
    put32(&mut file, o + 8, read_only as u32);
    put32(&mut file, o + 20, code_at as u32);
    if wide {
        put64(&mut file, o + 24, base);
    } else {
        put32(&mut file, o + 24, data_at as u32);
        put32(&mut file, o + 28, base as u32);
    }
    put32(&mut file, o + 32, SECTION_ALIGNMENT as u32);
    put32(&mut file, o + 36, FILE_ALIGNMENT as u32);
    // For Windows 10 and newer: the system, the file and the subsystem.
    for version in [40, 44, 48] {
        put16(&mut file, o + version, 10);
    }
    let end = moves_at + moves.len();
    put32(&mut file, o + 56, end.next_multiple_of(SECTION_ALIGNMENT) as u32);
    put32(&mut file, o + 60, headers_len as u32);
    let checksum_at = o + 64;
    // The kernel's own subsystem, as every layout file.
    put16(&mut file, o + 68, 1);
    // It may be loaded anywhere, and its data never runs (the 32-bit one also says that it
    // has no exception handlers, the 64-bit one that it may be loaded high up).
    put16(&mut file, o + 70, if wide { 0x0160 } else { 0x0540 });
    let directories = if wide {
        for (at, v) in [(72, 0x4_0000), (80, 0x1000), (88, 0x10_0000), (96, 0x1000)] {
            put64(&mut file, o + at, v);
        }
        o + 112
    } else {
        for (at, v) in [(72, 0x4_0000), (76, 0x1000), (80, 0x10_0000), (84, 0x1000)] {
            put32(&mut file, o + at, v);
        }
        o + 96
    };
    put32(&mut file, directories - 4, 16);
    // The export table, the resources and the relocations.
    for (index, at, len) in [
        (0, data_at + exports, exports_len),
        (2, resources_at, resources.len()),
        (5, moves_at, moves.len()),
    ] {
        put32(&mut file, directories + 8 * index, at as u32);
        put32(&mut file, directories + 8 * index + 4, len as u32);
    }

    let mut entry = o + optional_len;
    for (name, address, bytes, flags) in sections {
        let offset = file.len();
        file[entry..entry + 8].copy_from_slice(name);
        put32(&mut file, entry + 8, bytes.len() as u32);
        put32(&mut file, entry + 12, address as u32);
        put32(&mut file, entry + 16, padded(bytes.len()) as u32);
        put32(&mut file, entry + 20, offset as u32);
        put32(&mut file, entry + 36, flags);
        file.extend_from_slice(bytes);
        file.resize(offset + padded(bytes.len()), 0);
        entry += 40;
    }
    let sum = checksum(&file, checksum_at);
    put32(&mut file, checksum_at, sum);
    file
}

/// The relocation table: for each page of memory with pointers in it, where they are.
fn relocations(mut moved: Vec<(usize, u16)>) -> Vec<u8> {
    moved.sort_unstable();
    let mut out = Vec::new();
    for page in moved.chunk_by(|a, b| a.0 / SECTION_ALIGNMENT == b.0 / SECTION_ALIGNMENT) {
        let mut entries: Vec<u16> = page.iter().map(|(at, kind)| kind << 12 | (at % SECTION_ALIGNMENT) as u16).collect();
        // A block's length is a multiple of four; an entry of zero says nothing.
        if entries.len() % 2 == 1 {
            entries.push(0);
        }
        let first = page[0].0 / SECTION_ALIGNMENT * SECTION_ALIGNMENT;
        out.extend_from_slice(&(first as u32).to_le_bytes());
        out.extend_from_slice(&((8 + 2 * entries.len()) as u32).to_le_bytes());
        for e in entries {
            out.extend_from_slice(&e.to_le_bytes());
        }
    }
    out
}

/// A program file's checksum: its 16-bit words added up with the carry added again, and
/// its length. The field that holds it, at `at`, counts as zero.
pub(crate) fn checksum(file: &[u8], at: usize) -> u32 {
    let mut sum = 0u32;
    for (i, pair) in file.chunks(2).enumerate() {
        if i == at / 2 || i == at / 2 + 1 {
            continue;
        }
        sum += u32::from(pair[0]) | u32::from(pair.get(1).copied().unwrap_or(0)) << 8;
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    sum + file.len() as u32
}

/// A number made from some bytes (FNV-1a): the same for the same bytes, and almost
/// certainly another for others.
pub fn fingerprint(bytes: &[u8]) -> u32 {
    bytes.iter().fold(0x811C_9DC5, |hash, b| (hash ^ u32::from(*b)).wrapping_mul(0x0100_0193))
}
