//! A small SPIR-V assembler: just what the load's shaders need (32-bit integers
//! and floats and their vectors, storage buffers, push constants, sampled
//! images, vertex and fragment inputs and outputs, structured loops and ifs, a
//! few atomics, ray queries). `shader.rs` writes the compute load with it,
//! `scene_shader.rs` the rendered scene, the picture check and the ray tracer;
//! [`check_module`] checks the structure of every module the crate builds.
//!
//! Why assembled by Rust code at run time rather than a shader compiler at build
//! time or a committed binary: no tool and no file can go missing or go stale,
//! the shader's constants come from the same Rust items the CPU's check uses
//! (`kernel.rs`), and the tests check the words directly. The crates that would
//! do this (a SPIR-V builder, a shader compiler) aren't among Candela's
//! dependencies, and the program is small.
//!
//! Control flow is always structured as Vulkan requires: a loop is header (with
//! its merge instruction) → condition → body → continue → header, an if is a
//! selection merge before a conditional branch. Variables of the function live
//! in its first block; values cross blocks only where their block dominates.

use std::collections::HashMap;

pub const MAGIC: u32 = 0x0723_0203;
/// SPIR-V 1.3: the newest Vulkan 1.1 takes, with the storage-buffer storage class
/// in its core.
pub const VERSION_1_3: u32 = 0x0001_0300;
/// SPIR-V 1.4: what the ray query extension asks for (Vulkan 1.2 takes it); its
/// entry points list every global variable they use, not only inputs and outputs.
pub const VERSION_1_4: u32 = 0x0001_0400;

/// Opcodes.
pub mod op {
    pub const EXTENSION: u16 = 10;
    pub const MEMORY_MODEL: u16 = 14;
    pub const ENTRY_POINT: u16 = 15;
    pub const EXECUTION_MODE: u16 = 16;
    pub const CAPABILITY: u16 = 17;
    pub const TYPE_VOID: u16 = 19;
    pub const TYPE_BOOL: u16 = 20;
    pub const TYPE_INT: u16 = 21;
    pub const TYPE_FLOAT: u16 = 22;
    pub const TYPE_VECTOR: u16 = 23;
    pub const TYPE_IMAGE: u16 = 25;
    pub const TYPE_SAMPLED_IMAGE: u16 = 27;
    pub const TYPE_RUNTIME_ARRAY: u16 = 29;
    pub const TYPE_STRUCT: u16 = 30;
    pub const TYPE_POINTER: u16 = 32;
    pub const TYPE_FUNCTION: u16 = 33;
    pub const CONSTANT: u16 = 43;
    pub const FUNCTION: u16 = 54;
    pub const FUNCTION_END: u16 = 56;
    pub const VARIABLE: u16 = 59;
    pub const LOAD: u16 = 61;
    pub const STORE: u16 = 62;
    pub const ACCESS_CHAIN: u16 = 65;
    pub const DECORATE: u16 = 71;
    pub const MEMBER_DECORATE: u16 = 72;
    pub const COMPOSITE_CONSTRUCT: u16 = 80;
    pub const COMPOSITE_EXTRACT: u16 = 81;
    pub const IMAGE_SAMPLE_IMPLICIT_LOD: u16 = 87;
    pub const IMAGE_SAMPLE_EXPLICIT_LOD: u16 = 88;
    pub const CONVERT_F_TO_U: u16 = 109;
    pub const CONVERT_U_TO_F: u16 = 112;
    pub const BITCAST: u16 = 124;
    pub const I_ADD: u16 = 128;
    pub const F_ADD: u16 = 129;
    pub const I_SUB: u16 = 130;
    pub const F_SUB: u16 = 131;
    pub const I_MUL: u16 = 132;
    pub const F_MUL: u16 = 133;
    pub const U_DIV: u16 = 134;
    pub const F_DIV: u16 = 136;
    pub const U_MOD: u16 = 137;
    pub const VECTOR_TIMES_SCALAR: u16 = 142;
    pub const LOGICAL_AND: u16 = 167;
    pub const SELECT: u16 = 169;
    pub const I_EQUAL: u16 = 170;
    pub const I_NOT_EQUAL: u16 = 171;
    pub const U_GREATER_THAN_EQUAL: u16 = 174;
    pub const U_LESS_THAN: u16 = 176;
    pub const SHIFT_RIGHT_LOGICAL: u16 = 194;
    pub const SHIFT_LEFT_LOGICAL: u16 = 196;
    pub const BITWISE_OR: u16 = 197;
    pub const BITWISE_XOR: u16 = 198;
    pub const BITWISE_AND: u16 = 199;
    pub const ATOMIC_I_ADD: u16 = 234;
    pub const ATOMIC_U_MIN: u16 = 237;
    pub const ATOMIC_OR: u16 = 241;
    pub const LOOP_MERGE: u16 = 246;
    pub const SELECTION_MERGE: u16 = 247;
    pub const LABEL: u16 = 248;
    pub const BRANCH: u16 = 249;
    pub const BRANCH_CONDITIONAL: u16 = 250;
    pub const RETURN: u16 = 253;
    // Ray queries (the ray query extension).
    pub const TYPE_RAY_QUERY: u16 = 4472;
    pub const RAY_QUERY_INITIALIZE: u16 = 4473;
    pub const RAY_QUERY_PROCEED: u16 = 4477;
    pub const RAY_QUERY_INTERSECTION_TYPE: u16 = 4479;
    pub const TYPE_ACCELERATION_STRUCTURE: u16 = 5341;
    pub const RAY_QUERY_INTERSECTION_T: u16 = 6018;
    pub const RAY_QUERY_INTERSECTION_INSTANCE_CUSTOM_INDEX: u16 = 6019;
    pub const RAY_QUERY_INTERSECTION_PRIMITIVE_INDEX: u16 = 6023;
    pub const RAY_QUERY_INTERSECTION_BARYCENTRICS: u16 = 6024;
}

/// Enumerants.
pub mod en {
    pub const CAPABILITY_SHADER: u32 = 1;
    pub const CAPABILITY_RAY_QUERY: u32 = 4472;
    pub const ADDRESSING_LOGICAL: u32 = 0;
    pub const MEMORY_GLSL450: u32 = 1;
    pub const MODEL_VERTEX: u32 = 0;
    pub const MODEL_FRAGMENT: u32 = 4;
    pub const MODEL_GL_COMPUTE: u32 = 5;
    pub const MODE_ORIGIN_UPPER_LEFT: u32 = 7;
    pub const MODE_LOCAL_SIZE: u32 = 17;
    pub const STORAGE_UNIFORM_CONSTANT: u32 = 0;
    pub const STORAGE_INPUT: u32 = 1;
    pub const STORAGE_OUTPUT: u32 = 3;
    pub const STORAGE_FUNCTION: u32 = 7;
    pub const STORAGE_PUSH_CONSTANT: u32 = 9;
    pub const STORAGE_STORAGE_BUFFER: u32 = 12;
    pub const DECO_BLOCK: u32 = 2;
    pub const DECO_ARRAY_STRIDE: u32 = 6;
    pub const DECO_BUILT_IN: u32 = 11;
    pub const DECO_FLAT: u32 = 14;
    pub const DECO_LOCATION: u32 = 30;
    pub const DECO_BINDING: u32 = 33;
    pub const DECO_DESCRIPTOR_SET: u32 = 34;
    pub const DECO_OFFSET: u32 = 35;
    pub const BUILT_IN_POSITION: u32 = 0;
    pub const BUILT_IN_FRAG_COORD: u32 = 15;
    pub const BUILT_IN_GLOBAL_INVOCATION_ID: u32 = 28;
    pub const BUILT_IN_VERTEX_INDEX: u32 = 42;
    pub const SCOPE_DEVICE: u32 = 1;
    pub const SEMANTICS_RELAXED: u32 = 0;
    pub const DIM_2D: u32 = 1;
    pub const IMAGE_OPERANDS_LOD: u32 = 0x2;
    /// Ray flags: every geometry opaque (no candidates to confirm).
    pub const RAY_FLAGS_OPAQUE: u32 = 1;
    /// A ray query's committed intersection (not its candidate).
    pub const RAY_QUERY_COMMITTED: u32 = 1;
}

/// Appends one instruction: its word count and opcode, then its operands.
pub fn inst(out: &mut Vec<u32>, opcode: u16, operands: &[u32]) {
    out.push(((operands.len() as u32 + 1) << 16) | u32::from(opcode));
    out.extend_from_slice(operands);
}

/// A string as SPIR-V words: UTF-8, nul-terminated, padded to whole words.
pub fn string_words(s: &str) -> Vec<u32> {
    let mut bytes = s.as_bytes().to_vec();
    bytes.push(0);
    while !bytes.len().is_multiple_of(4) {
        bytes.push(0);
    }
    bytes.chunks(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect()
}

/// A module under construction: its sections, in the order SPIR-V wants them.
#[derive(Default)]
pub struct Module {
    bound: u32,
    version: u32,
    header: Vec<u32>,
    entry: Vec<u32>,
    annotations: Vec<u32>,
    globals: Vec<u32>,
    /// The function's first block's variables (they must come first in it).
    locals: Vec<u32>,
    code: Vec<u32>,
    consts: HashMap<(u32, u32), u32>,
    pointers: HashMap<(u32, u32), u32>,
}

impl Module {
    pub fn new() -> Self {
        Self { bound: 1, version: VERSION_1_3, ..Self::default() }
    }

    /// The SPIR-V version the module declares (1.3 unless set).
    pub fn declare_version(&mut self, v: u32) {
        self.version = v;
    }

    /// An extension the module uses (after its capabilities, before the memory model).
    pub fn extension(&mut self, name: &str) {
        inst(&mut self.header, op::EXTENSION, &string_words(name));
    }

    /// A new id.
    pub fn id(&mut self) -> u32 {
        let id = self.bound;
        self.bound += 1;
        id
    }

    pub fn capability(&mut self, c: u32) {
        inst(&mut self.header, op::CAPABILITY, &[c]);
    }

    pub fn memory_model(&mut self) {
        inst(&mut self.header, op::MEMORY_MODEL, &[en::ADDRESSING_LOGICAL, en::MEMORY_GLSL450]);
    }

    /// The compute entry point `name` at `func`, with its interface variables
    /// (Input ones, SPIR-V 1.3) and its workgroup size.
    pub fn entry_point(&mut self, func: u32, name: &str, interface: &[u32], local_size: [u32; 3]) {
        self.entry(en::MODEL_GL_COMPUTE, func, name, interface);
        self.mode(func, en::MODE_LOCAL_SIZE, &local_size);
    }

    /// An entry point of execution model `model` (vertex, fragment, compute).
    pub fn entry(&mut self, model: u32, func: u32, name: &str, interface: &[u32]) {
        let mut ops = vec![model, func];
        ops.extend(string_words(name));
        ops.extend_from_slice(interface);
        inst(&mut self.entry, op::ENTRY_POINT, &ops);
    }

    /// An execution mode of the entry point at `func`.
    pub fn mode(&mut self, func: u32, mode: u32, args: &[u32]) {
        let mut ops = vec![func, mode];
        ops.extend_from_slice(args);
        inst(&mut self.entry, op::EXECUTION_MODE, &ops);
    }

    pub fn decorate(&mut self, target: u32, decoration: u32, args: &[u32]) {
        let mut ops = vec![target, decoration];
        ops.extend_from_slice(args);
        inst(&mut self.annotations, op::DECORATE, &ops);
    }

    pub fn member_decorate(&mut self, target: u32, member: u32, decoration: u32, args: &[u32]) {
        let mut ops = vec![target, member, decoration];
        ops.extend_from_slice(args);
        inst(&mut self.annotations, op::MEMBER_DECORATE, &ops);
    }

    /// A type or other global with a result id and no result type.
    pub fn global(&mut self, opcode: u16, operands: &[u32]) -> u32 {
        let id = self.id();
        let mut ops = vec![id];
        ops.extend_from_slice(operands);
        inst(&mut self.globals, opcode, &ops);
        id
    }

    /// A global with a result type (constants, variables).
    pub fn global_typed(&mut self, opcode: u16, ty: u32, operands: &[u32]) -> u32 {
        let id = self.id();
        let mut ops = vec![ty, id];
        ops.extend_from_slice(operands);
        inst(&mut self.globals, opcode, &ops);
        id
    }

    /// The constant `bits` of type `ty` (once per value).
    pub fn constant(&mut self, ty: u32, bits: u32) -> u32 {
        if let Some(&id) = self.consts.get(&(ty, bits)) {
            return id;
        }
        let id = self.global_typed(op::CONSTANT, ty, &[bits]);
        self.consts.insert((ty, bits), id);
        id
    }

    /// The pointer type to `ty` in `storage` (once per pair).
    pub fn pointer(&mut self, storage: u32, ty: u32) -> u32 {
        if let Some(&id) = self.pointers.get(&(storage, ty)) {
            return id;
        }
        let id = self.global(op::TYPE_POINTER, &[storage, ty]);
        self.pointers.insert((storage, ty), id);
        id
    }

    /// A variable of the function (its first block).
    pub fn local(&mut self, ptr_ty: u32) -> u32 {
        let id = self.id();
        inst(&mut self.locals, op::VARIABLE, &[ptr_ty, id, en::STORAGE_FUNCTION]);
        id
    }

    /// An instruction of the function with a result.
    pub fn op(&mut self, opcode: u16, ty: u32, operands: &[u32]) -> u32 {
        let id = self.id();
        let mut ops = vec![ty, id];
        ops.extend_from_slice(operands);
        inst(&mut self.code, opcode, &ops);
        id
    }

    /// An instruction of the function without a result.
    pub fn op0(&mut self, opcode: u16, operands: &[u32]) {
        inst(&mut self.code, opcode, operands);
    }

    pub fn label(&mut self, id: u32) {
        inst(&mut self.code, op::LABEL, &[id]);
    }

    /// `if cond { then }`; the current block goes on after it.
    pub fn if_then(&mut self, cond: u32, then: impl FnOnce(&mut Self)) {
        let (t, merge) = (self.id(), self.id());
        self.op0(op::SELECTION_MERGE, &[merge, 0]);
        self.op0(op::BRANCH_CONDITIONAL, &[cond, t, merge]);
        self.label(t);
        then(self);
        self.op0(op::BRANCH, &[merge]);
        self.label(merge);
    }

    /// `while cond() { body(); step() }`: `cond` runs in its own block, which
    /// dominates the body and the step, so values it makes can be used there.
    pub fn while_loop(&mut self, cond: impl FnOnce(&mut Self) -> u32, body: impl FnOnce(&mut Self), step: impl FnOnce(&mut Self)) {
        let (header, test, inner, cont, merge) = (self.id(), self.id(), self.id(), self.id(), self.id());
        self.op0(op::BRANCH, &[header]);
        self.label(header);
        self.op0(op::LOOP_MERGE, &[merge, cont, 0]);
        self.op0(op::BRANCH, &[test]);
        self.label(test);
        let c = cond(self);
        self.op0(op::BRANCH_CONDITIONAL, &[c, inner, merge]);
        self.label(inner);
        body(self);
        self.op0(op::BRANCH, &[cont]);
        self.label(cont);
        step(self);
        self.op0(op::BRANCH, &[header]);
        self.label(merge);
    }

    /// The finished module: `func` (of type `func_ty`, returning `void_ty`) holds
    /// the code written; its first block is `first`.
    pub fn finish(mut self, void_ty: u32, func: u32, func_ty: u32, first: u32) -> Vec<u32> {
        let mut words = vec![MAGIC, self.version, 0, 0, 0];
        words.append(&mut self.header);
        words.append(&mut self.entry);
        words.append(&mut self.annotations);
        words.append(&mut self.globals);
        inst(&mut words, op::FUNCTION, &[void_ty, func, 0, func_ty]);
        inst(&mut words, op::LABEL, &[first]);
        words.append(&mut self.locals);
        words.append(&mut self.code);
        inst(&mut words, op::RETURN, &[]);
        inst(&mut words, op::FUNCTION_END, &[]);
        words[3] = self.bound;
        words
    }
}

/// Walks a module's instructions: (opcode, operands). None when a word count
/// doesn't fit.
pub fn instructions(words: &[u32]) -> Option<Vec<(u16, &[u32])>> {
    let mut out = Vec::new();
    let mut i = 5;
    while i < words.len() {
        let count = (words[i] >> 16) as usize;
        if count == 0 || i + count > words.len() {
            return None;
        }
        out.push(((words[i] & 0xFFFF) as u16, &words[i + 1..i + count]));
        i += count;
    }
    Some(out)
}

/// Where an instruction keeps its result id: none, the first operand (types,
/// labels), or the second, after its result type. `None` for an opcode this
/// assembler doesn't write.
fn result_at(opcode: u16) -> Option<Option<usize>> {
    use op::*;
    Some(match opcode {
        TYPE_VOID | TYPE_BOOL | TYPE_INT | TYPE_FLOAT | TYPE_VECTOR | TYPE_IMAGE | TYPE_SAMPLED_IMAGE | TYPE_RUNTIME_ARRAY
        | TYPE_STRUCT | TYPE_POINTER | TYPE_FUNCTION | TYPE_RAY_QUERY | TYPE_ACCELERATION_STRUCTURE | LABEL => Some(0),
        CONSTANT | VARIABLE | FUNCTION | LOAD | ACCESS_CHAIN | COMPOSITE_CONSTRUCT | COMPOSITE_EXTRACT
        | IMAGE_SAMPLE_IMPLICIT_LOD | IMAGE_SAMPLE_EXPLICIT_LOD | CONVERT_F_TO_U | CONVERT_U_TO_F | BITCAST | I_ADD | F_ADD
        | I_SUB | F_SUB | I_MUL | F_MUL | U_DIV | F_DIV | U_MOD | VECTOR_TIMES_SCALAR | LOGICAL_AND | SELECT | I_EQUAL
        | I_NOT_EQUAL | U_GREATER_THAN_EQUAL | U_LESS_THAN | SHIFT_RIGHT_LOGICAL | SHIFT_LEFT_LOGICAL | BITWISE_OR
        | BITWISE_XOR | BITWISE_AND | ATOMIC_I_ADD | ATOMIC_U_MIN | ATOMIC_OR | RAY_QUERY_PROCEED
        | RAY_QUERY_INTERSECTION_TYPE | RAY_QUERY_INTERSECTION_T | RAY_QUERY_INTERSECTION_INSTANCE_CUSTOM_INDEX
        | RAY_QUERY_INTERSECTION_PRIMITIVE_INDEX | RAY_QUERY_INTERSECTION_BARYCENTRICS => Some(1),
        EXTENSION | MEMORY_MODEL | ENTRY_POINT | EXECUTION_MODE | CAPABILITY | FUNCTION_END | STORE | DECORATE
        | MEMBER_DECORATE | LOOP_MERGE | SELECTION_MERGE | BRANCH | BRANCH_CONDITIONAL | RETURN | RAY_QUERY_INITIALIZE => None,
        _ => return None,
    })
}

/// The section an instruction belongs to, in the order SPIR-V wants them
/// (section 2.4 of the SPIR-V specification): 0 capabilities, 1 extensions,
/// 3 the memory model, 4 entry points, 5 execution modes, 7 annotations, 8
/// types, constants and global variables, 9 functions.
fn section(opcode: u16, in_function: bool) -> u8 {
    match opcode {
        _ if in_function => 9,
        op::CAPABILITY => 0,
        op::EXTENSION => 1,
        op::MEMORY_MODEL => 3,
        op::ENTRY_POINT => 4,
        op::EXECUTION_MODE => 5,
        op::DECORATE | op::MEMBER_DECORATE => 7,
        op::FUNCTION => 9,
        _ => 8,
    }
}

/// Checks a module's structure, as far as this assembler's instructions go:
/// the header; every word count; the sections in order; one memory model and
/// at least one entry point; every result id defined once and below the bound,
/// every result type defined before it is used; every decoration's target,
/// every entry point's function and interface variables (inputs and outputs
/// only before SPIR-V 1.4) and every branch target defined; functions made of
/// blocks that each start with a label and end in a branch or return, merge
/// instructions right before their branch, the variables of a function first in
/// its first block. Not a full validator (no type checking of operands), but it
/// catches what goes wrong when instructions are written by hand.
pub fn check_module(words: &[u32]) -> Result<(), String> {
    if words.len() < 5 || words[0] != MAGIC {
        return Err("no SPIR-V header".into());
    }
    let version = words[1];
    if !(0x0001_0000..=0x0001_0500).contains(&version) || version & 0xFF00_00FF != 0 {
        return Err(format!("version {version:#x}"));
    }
    let bound = words[3];
    if words[4] != 0 {
        return Err("the schema word isn't 0".into());
    }
    let list = instructions(words).ok_or("a word count doesn't fit")?;
    let mut defined = std::collections::HashMap::new();
    let mut last_section = 0u8;
    let mut in_function = false;
    // Inside a function: a block is open; only variables so far in the first block.
    let mut block_open = false;
    let mut first_block = false;
    let mut variables_allowed = false;
    let mut models = 0;
    let mut entries = Vec::new();
    let mut targets = Vec::new();
    let mut deco_targets = Vec::new();
    let mut global_vars = std::collections::HashMap::new();
    for (i, (opcode, ops)) in list.iter().enumerate() {
        let at = result_at(*opcode).ok_or_else(|| format!("opcode {opcode} isn't one this assembler writes"))?;
        let sec = section(*opcode, in_function);
        if sec < last_section {
            return Err(format!("opcode {opcode} out of its section (instruction {i})"));
        }
        last_section = sec;
        if let Some(pos) = at {
            let id = *ops.get(pos).ok_or_else(|| format!("opcode {opcode} without its result id"))?;
            if id == 0 || id >= bound {
                return Err(format!("id {id} of opcode {opcode} outside the bound {bound}"));
            }
            if pos == 1 && !defined.contains_key(&ops[0]) {
                return Err(format!("the result type {} of opcode {opcode} isn't defined before it", ops[0]));
            }
            if defined.insert(id, *opcode).is_some() {
                return Err(format!("id {id} defined twice (opcode {opcode})"));
            }
        }
        match *opcode {
            op::MEMORY_MODEL => models += 1,
            op::ENTRY_POINT => entries.push(*ops),
            op::DECORATE | op::MEMBER_DECORATE => deco_targets.push(ops[0]),
            op::VARIABLE if !in_function => {
                global_vars.insert(ops[1], ops[2]);
            }
            op::FUNCTION => {
                if in_function {
                    return Err("a function inside a function".into());
                }
                in_function = true;
                first_block = true;
            }
            op::FUNCTION_END => {
                if block_open {
                    return Err("a function's last block has no end".into());
                }
                in_function = false;
            }
            op::LABEL => {
                if block_open {
                    return Err(format!("block {} starts before the one before ended", ops[0]));
                }
                block_open = true;
                variables_allowed = first_block;
                first_block = false;
            }
            op::VARIABLE => {
                if !variables_allowed {
                    return Err(format!("variable {} isn't at the start of the function's first block", ops[1]));
                }
                if ops[2] != en::STORAGE_FUNCTION {
                    return Err(format!("variable {} of a function isn't in function storage", ops[1]));
                }
            }
            op::BRANCH | op::BRANCH_CONDITIONAL | op::RETURN => {
                if !block_open {
                    return Err(format!("opcode {opcode} outside a block"));
                }
                block_open = false;
                variables_allowed = false;
                match *opcode {
                    op::BRANCH => targets.push(ops[0]),
                    op::BRANCH_CONDITIONAL => targets.extend_from_slice(&ops[1..3]),
                    _ => {}
                }
            }
            op::LOOP_MERGE | op::SELECTION_MERGE => {
                let next = list.get(i + 1).map(|x| x.0);
                let want = if *opcode == op::LOOP_MERGE { [op::BRANCH, op::BRANCH_CONDITIONAL] } else { [op::BRANCH_CONDITIONAL; 2] };
                if !next.is_some_and(|n| want.contains(&n)) {
                    return Err(format!("merge instruction {opcode} isn't right before its branch"));
                }
                targets.push(ops[0]);
                if *opcode == op::LOOP_MERGE {
                    targets.push(ops[1]);
                }
                variables_allowed = false;
            }
            _ if in_function => {
                if !block_open {
                    return Err(format!("opcode {opcode} outside a block"));
                }
                variables_allowed = false;
            }
            _ => {}
        }
    }
    if in_function {
        return Err("a function without its end".into());
    }
    if models != 1 {
        return Err(format!("{models} memory models"));
    }
    if entries.is_empty() {
        return Err("no entry point".into());
    }
    for e in &entries {
        if defined.get(&e[1]) != Some(&op::FUNCTION) {
            return Err(format!("entry point function {} isn't a function", e[1]));
        }
        // The interface: after the nul-terminated name.
        let name_words = e[2..].iter().position(|w| w.to_le_bytes().contains(&0)).ok_or("an entry point's name has no end")? + 1;
        for id in &e[2 + name_words..] {
            let storage = global_vars.get(id).ok_or_else(|| format!("interface id {id} isn't a global variable"))?;
            if version < VERSION_1_4 && ![en::STORAGE_INPUT, en::STORAGE_OUTPUT].contains(storage) {
                return Err(format!("interface variable {id} isn't an input or output (before SPIR-V 1.4)"));
            }
        }
    }
    for t in targets {
        if defined.get(&t) != Some(&op::LABEL) {
            return Err(format!("branch target {t} isn't a label"));
        }
    }
    for t in deco_targets {
        if !defined.contains_key(&t) {
            return Err(format!("decoration target {t} isn't defined"));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_are_nul_terminated_whole_words() {
        assert_eq!(string_words("main"), vec![u32::from_le_bytes(*b"main"), 0]);
        assert_eq!(string_words("abc"), vec![u32::from_le_bytes(*b"abc\0")]);
    }

    #[test]
    fn instructions_carry_their_word_count() {
        let mut v = Vec::new();
        inst(&mut v, op::CAPABILITY, &[en::CAPABILITY_SHADER]);
        assert_eq!(v, vec![(2 << 16) | 17, 1]);
        let mut m = Module::new();
        let a = m.id();
        let ty = m.global(op::TYPE_INT, &[32, 0]);
        assert_eq!(m.constant(ty, 5), m.constant(ty, 5));
        assert_ne!(m.constant(ty, 5), m.constant(ty, 6));
        assert!(a < ty);
    }

    /// The smallest compute module: an entry point and an empty function.
    fn tiny() -> Vec<u32> {
        let mut m = Module::new();
        m.capability(en::CAPABILITY_SHADER);
        m.memory_model();
        let void = m.global(op::TYPE_VOID, &[]);
        let fty = m.global(op::TYPE_FUNCTION, &[void]);
        let (f, first) = (m.id(), m.id());
        m.entry_point(f, "main", &[], [1, 1, 1]);
        m.finish(void, f, fty, first)
    }

    #[test]
    fn the_checker_takes_a_good_module_and_finds_what_is_wrong() {
        let good = tiny();
        assert_eq!(check_module(&good), Ok(()));
        // A word count past the end.
        let mut bad = good.clone();
        let last = bad.len() - 1;
        bad[last] = (5 << 16) | u32::from(op::FUNCTION_END);
        assert!(check_module(&bad).is_err());
        // An id at the bound.
        let mut bad = good.clone();
        bad[3] -= 1;
        assert!(check_module(&bad).unwrap_err().contains("bound"));
        // The memory model after the entry point.
        let list = instructions(&good).unwrap();
        assert_eq!(list[1].0, op::MEMORY_MODEL);
        let mut bad = good[..5].to_vec();
        for (o, ops) in [list[0], list[2], list[1]].into_iter().chain(list[3..].iter().copied()) {
            inst(&mut bad, o, ops);
        }
        assert!(check_module(&bad).unwrap_err().contains("section"));
        // A block without its end.
        let mut bad = good.clone();
        let ret = bad.iter().rposition(|w| *w == (1 << 16) | u32::from(op::RETURN)).unwrap();
        bad.remove(ret);
        assert!(check_module(&bad).is_err());
        // An opcode it doesn't know.
        let mut bad = good.clone();
        bad.insert(5, (1 << 16) | 9999);
        assert!(check_module(&bad).unwrap_err().contains("9999"));
    }
}
