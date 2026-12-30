//! The benchmark's own shaders, written with [`crate::spirv`]. They are kept
//! apart from the stability test's (`shader.rs`, `scene_shader.rs`) on purpose:
//! those may change when the test gets better, the benchmark's work may not
//! ([`super::VERSION_RAYS`]).
//!
//! - [`compute`]: the arithmetic and the memory work, one compute shader with
//!   the bindings and the push constants of the test's ([`crate::kernel::Push`]):
//!   0 the result buffer, 1 the memory buffer.
//! - [`fragment`]: the rendered picture's fragment shader, with the inputs,
//!   outputs and push constants of [`crate::scene_shader::scene_fragment`].

use crate::kernel::{GOLD, GROUP, MODE_COMPUTE, MODE_FILL, STATS_WORDS, TAG_SALT};
use crate::spirv::{Module, en, op};
use std::cell::Cell;

/// `mode`: read every word of the memory buffer, count those that aren't the
/// pattern of `pass`, and write the pattern of `pass + 1` in its place.
pub const MODE_MEMORY: u32 = 3;
/// Float chains per job, and steps of each per turn of the loop.
pub const CHAINS: u32 = 8;
pub const STEPS: u32 = 8;
/// Operations on floats in a step: `r · (x − x · x)`.
pub const FLOPS_PER_STEP: u32 = 3;

const MIX: u32 = 0x2C1B_3C6D;
const PATTERN: u32 = 0x85EB_CA6B;
const SALT: u32 = 0x632B_E5AB;

struct Ty {
    void: u32,
    bool: u32,
    u32: u32,
    i32: u32,
    f32: u32,
    v2f: u32,
    v4f: u32,
    v3u: u32,
    func: u32,
}

fn types(m: &mut Module) -> Ty {
    let void = m.global(op::TYPE_VOID, &[]);
    let bool_ = m.global(op::TYPE_BOOL, &[]);
    let u32_ = m.global(op::TYPE_INT, &[32, 0]);
    let i32_ = m.global(op::TYPE_INT, &[32, 1]);
    let f32_ = m.global(op::TYPE_FLOAT, &[32]);
    let v2f = m.global(op::TYPE_VECTOR, &[f32_, 2]);
    let v4f = m.global(op::TYPE_VECTOR, &[f32_, 4]);
    let v3u = m.global(op::TYPE_VECTOR, &[u32_, 3]);
    let func = m.global(op::TYPE_FUNCTION, &[void]);
    Ty { void, bool: bool_, u32: u32_, i32: i32_, f32: f32_, v2f, v4f, v3u, func }
}

/// Shorthands over [`Module`].
struct B<'a> {
    m: &'a mut Module,
    t: &'a Ty,
}

impl B<'_> {
    fn k(&mut self, v: u32) -> u32 {
        self.m.constant(self.t.u32, v)
    }
    fn kf(&mut self, v: f32) -> u32 {
        self.m.constant(self.t.f32, v.to_bits())
    }
    fn u(&mut self, opcode: u16, a: u32, b: u32) -> u32 {
        self.m.op(opcode, self.t.u32, &[a, b])
    }
    fn uk(&mut self, opcode: u16, a: u32, v: u32) -> u32 {
        let k = self.k(v);
        self.u(opcode, a, k)
    }
    fn f(&mut self, opcode: u16, a: u32, b: u32) -> u32 {
        self.m.op(opcode, self.t.f32, &[a, b])
    }
    fn fk(&mut self, opcode: u16, a: u32, v: f32) -> u32 {
        let k = self.kf(v);
        self.f(opcode, a, k)
    }
    fn cmp(&mut self, opcode: u16, a: u32, b: u32) -> u32 {
        self.m.op(opcode, self.t.bool, &[a, b])
    }
    fn select(&mut self, c: u32, a: u32, b: u32) -> u32 {
        self.m.op(op::SELECT, self.t.u32, &[c, a, b])
    }
    fn load(&mut self, ty: u32, ptr: u32) -> u32 {
        self.m.op(op::LOAD, ty, &[ptr])
    }
    fn store(&mut self, ptr: u32, v: u32) {
        self.m.op0(op::STORE, &[ptr, v]);
    }
    fn bits(&mut self, f: u32) -> u32 {
        self.m.op(op::BITCAST, self.t.u32, &[f])
    }
    fn part(&mut self, ty: u32, v: u32, i: u32) -> u32 {
        self.m.op(op::COMPOSITE_EXTRACT, ty, &[v, i])
    }
    fn param(&mut self, pc: (u32, u32), i: u32) -> u32 {
        let idx = self.m.constant(self.t.i32, i);
        let p = self.m.op(op::ACCESS_CHAIN, pc.1, &[pc.0, idx]);
        self.load(self.t.u32, p)
    }
    fn word(&mut self, ptr_ty: u32, var: u32, index: u32) -> u32 {
        let zero = self.m.constant(self.t.i32, 0);
        self.m.op(op::ACCESS_CHAIN, ptr_ty, &[var, zero, index])
    }
    /// [`crate::kernel::hash32`]'s steps.
    fn hash(&mut self, x: u32) -> u32 {
        let t = self.uk(op::SHIFT_RIGHT_LOGICAL, x, 16);
        let x = self.u(op::BITWISE_XOR, x, t);
        let x = self.uk(op::I_MUL, x, 0x7FEB_352D);
        let t = self.uk(op::SHIFT_RIGHT_LOGICAL, x, 15);
        let x = self.u(op::BITWISE_XOR, x, t);
        let x = self.uk(op::I_MUL, x, 0x846C_A68B);
        let t = self.uk(op::SHIFT_RIGHT_LOGICAL, x, 16);
        self.u(op::BITWISE_XOR, x, t)
    }
    /// `(h ^ x) · odd + k`, then a rotation: a different `x` always gives a
    /// different word.
    fn mix(&mut self, h: u32, x: u32, k: u32) -> u32 {
        let h = self.u(op::BITWISE_XOR, h, x);
        let h = self.uk(op::I_MUL, h, MIX);
        let h = self.uk(op::I_ADD, h, k);
        let l = self.uk(op::SHIFT_LEFT_LOGICAL, h, 7);
        let r = self.uk(op::SHIFT_RIGHT_LOGICAL, h, 25);
        self.u(op::BITWISE_OR, l, r)
    }
    /// What word `at` holds after pass `pass` ([`super::pattern`]).
    fn pattern(&mut self, at: u32, pass: u32) -> u32 {
        let p = self.uk(op::I_MUL, pass, GOLD);
        let a = self.u(op::I_ADD, at, p);
        let a = self.uk(op::I_MUL, a, PATTERN);
        let odd = self.uk(op::BITWISE_AND, pass, 1);
        let zero = self.k(0);
        let invert = self.u(op::I_SUB, zero, odd);
        self.u(op::BITWISE_XOR, a, invert)
    }
    /// `r · (x − x · x)`: a chain that stays between 0 and 1 and never settles,
    /// so a wrong bit grows instead of fading.
    fn step(&mut self, x: u32, r: u32) -> u32 {
        let xx = self.f(op::F_MUL, x, x);
        let y = self.f(op::F_SUB, x, xx);
        self.f(op::F_MUL, r, y)
    }
}

fn variable(m: &mut Module, storage: u32, ty: u32) -> u32 {
    let ptr = m.pointer(storage, ty);
    m.global_typed(op::VARIABLE, ptr, &[storage])
}

/// A block of `n` push-constant words: its variable and a word's pointer type.
fn push_block(m: &mut Module, word: u32, n: u32) -> (u32, u32) {
    let block = m.global(op::TYPE_STRUCT, &vec![word; n as usize]);
    m.decorate(block, en::DECO_BLOCK, &[]);
    for i in 0..n {
        m.member_decorate(block, i, en::DECO_OFFSET, &[4 * i]);
    }
    let var = variable(m, en::STORAGE_PUSH_CONSTANT, block);
    (var, m.pointer(en::STORAGE_PUSH_CONSTANT, word))
}

fn storage(m: &mut Module, words: u32, binding: u32) -> u32 {
    let block = m.global(op::TYPE_STRUCT, &[words]);
    m.decorate(block, en::DECO_BLOCK, &[]);
    m.member_decorate(block, 0, en::DECO_OFFSET, &[0]);
    let var = variable(m, en::STORAGE_STORAGE_BUFFER, block);
    m.decorate(var, en::DECO_DESCRIPTOR_SET, &[0]);
    m.decorate(var, en::DECO_BINDING, &[binding]);
    var
}

/// The words of [`crate::kernel::Push`] the shader reads, by their place.
mod p {
    pub const MODE: u32 = 0;
    pub const JOBS: u32 = 1;
    pub const CAPACITY: u32 = 2;
    pub const TURNS: u32 = 3;
    pub const SEED: u32 = 4;
    pub const TAG: u32 = 5;
    pub const PASS: u32 = 7;
    pub const FLIP: u32 = 9;
    pub const THREADS: u32 = 10;
    pub const WORDS: u32 = 11;
}

/// The arithmetic (every job twice, as the test's: `kernel.rs`), the memory
/// buffer's first fill, and the memory work.
pub fn compute() -> Vec<u32> {
    let mut m = Module::new();
    m.capability(en::CAPABILITY_SHADER);
    m.memory_model();
    let t = types(&mut m);
    let gid = variable(&mut m, en::STORAGE_INPUT, t.v3u);
    m.decorate(gid, en::DECO_BUILT_IN, &[en::BUILT_IN_GLOBAL_INVOCATION_ID]);
    let words = m.global(op::TYPE_RUNTIME_ARRAY, &[t.u32]);
    m.decorate(words, en::DECO_ARRAY_STRIDE, &[4]);
    let out = storage(&mut m, words, 0);
    let mem = storage(&mut m, words, 1);
    let ptr = m.pointer(en::STORAGE_STORAGE_BUFFER, t.u32);
    let pc = push_block(&mut m, t.u32, 12);
    let fn_u32 = m.pointer(en::STORAGE_FUNCTION, t.u32);
    let fn_f32 = m.pointer(en::STORAGE_FUNCTION, t.f32);
    let (func, first) = (m.id(), m.id());
    m.entry_point(func, crate::shader::ENTRY, &[gid], [GROUP, 1, 1]);
    let (v_k, v_a, v_b) = (m.local(fn_u32), m.local(fn_u32), m.local(fn_u32));
    let v_x: Vec<u32> = (0..CHAINS).map(|_| m.local(fn_f32)).collect();
    let mut b = B { m: &mut m, t: &t };
    let ids = b.load(t.v3u, gid);
    let g = b.part(t.u32, ids, 0);
    let mode = b.param(pc, p::MODE);

    let want = b.k(MODE_COMPUTE);
    let is = b.cmp(op::I_EQUAL, mode, want);
    b.m.if_then(is, |m| {
        let mut b = B { m, t: &t };
        let jobs = b.param(pc, p::JOBS);
        let both = b.u(op::I_ADD, jobs, jobs);
        let inside = b.cmp(op::U_LESS_THAN, g, both);
        b.m.if_then(inside, |m| {
            let mut b = B { m, t: &t };
            let second = b.cmp(op::U_GREATER_THAN_EQUAL, g, jobs);
            let (one, zero) = (b.k(1), b.k(0));
            let copy = b.select(second, one, zero);
            let back = b.u(op::I_MUL, copy, jobs);
            let j = b.u(op::I_SUB, g, back);
            let seed = b.param(pc, p::SEED);
            let salted = b.uk(op::I_ADD, seed, SALT);
            let s = b.hash(salted);
            let js = b.u(op::BITWISE_XOR, j, s);
            let h = b.hash(js);
            b.store(v_a, h);
            let h2 = b.uk(op::BITWISE_XOR, h, PATTERN);
            b.store(v_b, h2);
            // The chains' starts: x from 0.1 to 0.9, r from 3.92 to 3.99.
            let mut rs = Vec::new();
            for (i, &vx) in v_x.iter().enumerate() {
                let mixed = b.uk(op::BITWISE_XOR, h, GOLD.wrapping_mul(i as u32 + 1));
                let u = b.hash(mixed);
                let top = b.uk(op::SHIFT_RIGHT_LOGICAL, u, 8);
                let f = b.m.op(op::CONVERT_U_TO_F, t.f32, &[top]);
                let f = b.fk(op::F_MUL, f, 0.8 / 16_777_216.0);
                let x = b.fk(op::F_ADD, f, 0.1);
                b.store(vx, x);
                let u = b.uk(op::I_MUL, u, GOLD);
                let top = b.uk(op::SHIFT_RIGHT_LOGICAL, u, 8);
                let f = b.m.op(op::CONVERT_U_TO_F, t.f32, &[top]);
                let f = b.fk(op::F_MUL, f, 0.07 / 16_777_216.0);
                rs.push(b.fk(op::F_ADD, f, 3.92));
            }
            b.store(v_k, zero);
            let turns = b.param(pc, p::TURNS);
            b.m.while_loop(
                |m| {
                    let mut b = B { m, t: &t };
                    let k = b.load(t.u32, v_k);
                    b.cmp(op::U_LESS_THAN, k, turns)
                },
                |m| {
                    let mut b = B { m, t: &t };
                    let mut xs: Vec<u32> = v_x.iter().map(|&v| b.load(t.f32, v)).collect();
                    for _ in 0..STEPS {
                        for (x, &r) in xs.iter_mut().zip(&rs) {
                            *x = b.step(*x, r);
                        }
                    }
                    // Every chain's bits into one of the two words.
                    for (half, var) in xs.chunks(CHAINS as usize / 2).zip([v_a, v_b]) {
                        let mut h = b.load(t.u32, var);
                        for &x in half {
                            let bits = b.bits(x);
                            h = b.u(op::BITWISE_XOR, h, bits);
                            h = b.uk(op::I_MUL, h, MIX);
                        }
                        b.store(var, h);
                    }
                    for (&v, &x) in v_x.iter().zip(&xs) {
                        b.store(v, x);
                    }
                },
                |m| {
                    let mut b = B { m, t: &t };
                    let k = b.load(t.u32, v_k);
                    let k = b.uk(op::I_ADD, k, 1);
                    b.store(v_k, k);
                },
            );
            let mut b = B { m: b.m, t: &t };
            // Test only: one bit of job `flip − 1`'s second copy.
            let flip = b.param(pc, p::FLIP);
            let j1 = b.uk(op::I_ADD, j, 1);
            let this = b.cmp(op::I_EQUAL, j1, flip);
            let bit = b.select(this, copy, zero);
            let tag = b.param(pc, p::TAG);
            let tag = b.uk(op::I_MUL, tag, GOLD);
            let tag = b.uk(op::I_ADD, tag, TAG_SALT);
            let capacity = b.param(pc, p::CAPACITY);
            let from = b.u(op::I_MUL, copy, capacity);
            let slot = b.u(op::I_ADD, from, j);
            let slot = b.uk(op::SHIFT_LEFT_LOGICAL, slot, 1);
            let at = b.uk(op::I_ADD, slot, STATS_WORDS as u32);
            let x = b.load(t.u32, v_a);
            let x = b.u(op::BITWISE_XOR, x, bit);
            let x = b.u(op::BITWISE_XOR, x, tag);
            let q = b.word(ptr, out, at);
            b.store(q, x);
            let at = b.uk(op::I_ADD, at, 1);
            let y = b.load(t.u32, v_b);
            let y = b.u(op::BITWISE_XOR, y, tag);
            let q = b.word(ptr, out, at);
            b.store(q, y);
        });
    });

    // The memory: invocation g has the words g, g + threads, g + 2·threads, …
    let mut b = B { m: b.m, t: &t };
    let total = b.param(pc, p::WORDS);
    let threads = b.param(pc, p::THREADS);
    let pass = b.param(pc, p::PASS);
    for (which, check) in [(MODE_FILL, false), (MODE_MEMORY, true)] {
        let mut b = B { m: b.m, t: &t };
        let want = b.k(which);
        let is = b.cmp(op::I_EQUAL, mode, want);
        b.m.if_then(is, |m| {
            let mut b = B { m, t: &t };
            let zero = b.k(0);
            b.store(v_k, g);
            b.store(v_a, zero);
            b.store(v_b, zero);
            let next = if check { b.uk(op::I_ADD, pass, 1) } else { pass };
            let at = Cell::new(0);
            b.m.while_loop(
                |m| {
                    let mut b = B { m, t: &t };
                    at.set(b.load(t.u32, v_k));
                    b.cmp(op::U_LESS_THAN, at.get(), total)
                },
                |m| {
                    let mut b = B { m, t: &t };
                    let q = b.word(ptr, mem, at.get());
                    if check {
                        let v = b.load(t.u32, q);
                        let want = b.pattern(at.get(), pass);
                        let d = b.u(op::BITWISE_XOR, v, want);
                        let (one, zero) = (b.k(1), b.k(0));
                        let wrong = b.cmp(op::I_NOT_EQUAL, d, zero);
                        let n = b.select(wrong, one, zero);
                        let bad = b.load(t.u32, v_a);
                        let bad = b.u(op::I_ADD, bad, n);
                        b.store(v_a, bad);
                        let bits = b.load(t.u32, v_b);
                        let bits = b.u(op::BITWISE_OR, bits, d);
                        b.store(v_b, bits);
                    }
                    let v = b.pattern(at.get(), next);
                    b.store(q, v);
                },
                |m| {
                    let mut b = B { m, t: &t };
                    let w = b.load(t.u32, v_k);
                    let w = b.u(op::I_ADD, w, threads);
                    b.store(v_k, w);
                },
            );
            if !check {
                return;
            }
            let mut b = B { m: b.m, t: &t };
            let bad = b.load(t.u32, v_a);
            let zero = b.k(0);
            // Test only: one wrong word more.
            let flip = b.param(pc, p::FLIP);
            let lead = b.cmp(op::I_EQUAL, g, zero);
            let asked = b.cmp(op::I_NOT_EQUAL, flip, zero);
            let add = b.m.op(op::LOGICAL_AND, t.bool, &[lead, asked]);
            let one = b.k(1);
            let add = b.select(add, one, zero);
            let bad = b.u(op::I_ADD, bad, add);
            let any = b.cmp(op::I_NOT_EQUAL, bad, zero);
            b.m.if_then(any, |m| {
                let mut b = B { m, t: &t };
                let scope = b.k(en::SCOPE_DEVICE);
                let sem = b.k(en::SEMANTICS_RELAXED);
                let (c0, c1) = (b.k(0), b.k(1));
                let q = b.word(ptr, out, c0);
                b.m.op(op::ATOMIC_I_ADD, t.u32, &[q, scope, sem, bad]);
                let bits = b.load(t.u32, v_b);
                let q = b.word(ptr, out, c1);
                b.m.op(op::ATOMIC_OR, t.u32, &[q, scope, sem, bits]);
            });
        });
    }
    m.finish(t.void, func, t.func, first)
}

/// The rendered picture's fragment shader: two textures at different sizes,
/// `rounds` rounds of colour math on four floats (the same bounded chains as
/// the arithmetic's), the colour out with the triangle's alpha, and the word
/// the picture's check looks at: every input, sample and result folded in.
pub fn fragment(rounds: u32) -> Vec<u32> {
    let mut m = Module::new();
    m.capability(en::CAPABILITY_SHADER);
    m.memory_model();
    let t = types(&mut m);
    let attr = variable(&mut m, en::STORAGE_INPUT, t.v4f);
    m.decorate(attr, en::DECO_LOCATION, &[0]);
    let tri = variable(&mut m, en::STORAGE_INPUT, t.u32);
    m.decorate(tri, en::DECO_LOCATION, &[1]);
    m.decorate(tri, en::DECO_FLAT, &[]);
    let frag = variable(&mut m, en::STORAGE_INPUT, t.v4f);
    m.decorate(frag, en::DECO_BUILT_IN, &[en::BUILT_IN_FRAG_COORD]);
    let color = variable(&mut m, en::STORAGE_OUTPUT, t.v4f);
    m.decorate(color, en::DECO_LOCATION, &[0]);
    let hash = variable(&mut m, en::STORAGE_OUTPUT, t.u32);
    m.decorate(hash, en::DECO_LOCATION, &[1]);
    let image = m.global(op::TYPE_IMAGE, &[t.f32, en::DIM_2D, 0, 0, 0, 1, 0]);
    let sampled = m.global(op::TYPE_SAMPLED_IMAGE, &[image]);
    let tex: Vec<u32> = (0..2)
        .map(|binding| {
            let v = variable(&mut m, en::STORAGE_UNIFORM_CONSTANT, sampled);
            m.decorate(v, en::DECO_DESCRIPTOR_SET, &[0]);
            m.decorate(v, en::DECO_BINDING, &[binding]);
            v
        })
        .collect();
    let pc = push_block(&mut m, t.u32, 3);
    let (func, first) = (m.id(), m.id());
    m.entry(en::MODEL_FRAGMENT, func, crate::shader::ENTRY, &[attr, tri, frag, color, hash]);
    m.mode(func, en::MODE_ORIGIN_UPPER_LEFT, &[]);
    let mut b = B { m: &mut m, t: &t };
    let a = b.load(t.v4f, attr);
    let [u, v, shade, alpha] = [0, 1, 2, 3].map(|i| b.part(t.f32, a, i));
    let mut samples = Vec::new();
    for (i, (scale, du, dv)) in [(1.0, 0.0, 0.0), (2.37, 0.31, 0.17)].into_iter().enumerate() {
        let x = b.fk(op::F_MUL, u, scale);
        let x = b.fk(op::F_ADD, x, du);
        let y = b.fk(op::F_MUL, v, scale);
        let y = b.fk(op::F_ADD, y, dv);
        let uv = b.m.op(op::COMPOSITE_CONSTRUCT, t.v2f, &[x, y]);
        let s = b.load(sampled, tex[i]);
        samples.push(b.m.op(op::IMAGE_SAMPLE_IMPLICIT_LOD, t.v4f, &[s, uv]));
    }
    // Each channel mixed by the shade and kept between 0.05 and 0.95, then the
    // rounds, each channel with its own factor.
    let one = b.kf(1.0);
    let rest = b.f(op::F_SUB, one, shade);
    let near = b.m.op(op::VECTOR_TIMES_SCALAR, t.v4f, &[samples[0], shade]);
    let far = b.m.op(op::VECTOR_TIMES_SCALAR, t.v4f, &[samples[1], rest]);
    let c = b.m.op(op::F_ADD, t.v4f, &[near, far]);
    let mut xs: Vec<u32> = (0..4)
        .map(|i| {
            let x = b.part(t.f32, c, i);
            let x = b.fk(op::F_MUL, x, 0.9);
            b.fk(op::F_ADD, x, 0.05)
        })
        .collect();
    let rs: Vec<u32> = [3.93f32, 3.95, 3.97, 3.99].iter().map(|r| b.kf(*r)).collect();
    for _ in 0..rounds {
        for (x, &r) in xs.iter_mut().zip(&rs) {
            *x = b.step(*x, r);
        }
    }
    let rgba = b.m.op(op::COMPOSITE_CONSTRUCT, t.v4f, &[xs[0], xs[1], xs[2], alpha]);
    b.store(color, rgba);
    let id = b.load(t.u32, tri);
    let id = b.uk(op::I_MUL, id, GOLD);
    let mut h = b.hash(id);
    let mut parts = vec![u, v];
    for &s in &samples {
        parts.extend([0, 1, 2, 3].map(|i| b.part(t.f32, s, i)));
    }
    parts.extend(&xs);
    for (k, x) in parts.into_iter().enumerate() {
        let x = b.bits(x);
        h = b.mix(h, x, k as u32);
    }
    let tag = b.param(pc, 0);
    let h = b.u(op::BITWISE_XOR, h, tag);
    // Test only: one bit of pixel `flip − 1`'s word.
    let at = b.load(t.v4f, frag);
    let (fx, fy) = (b.part(t.f32, at, 0), b.part(t.f32, at, 1));
    let px = b.m.op(op::CONVERT_F_TO_U, t.u32, &[fx]);
    let py = b.m.op(op::CONVERT_F_TO_U, t.u32, &[fy]);
    let width = b.param(pc, 2);
    let row = b.u(op::I_MUL, py, width);
    let pixel = b.u(op::I_ADD, row, px);
    let next = b.uk(op::I_ADD, pixel, 1);
    let flip = b.param(pc, 1);
    let here = b.cmp(op::I_EQUAL, next, flip);
    let (one, zero) = (b.k(1), b.k(0));
    let bit = b.select(here, one, zero);
    let h = b.u(op::BITWISE_XOR, h, bit);
    b.store(hash, h);
    m.finish(t.void, func, t.func, first)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spirv::check_module;

    #[test]
    fn the_shaders_are_whole_modules() {
        check_module(&compute()).unwrap();
        check_module(&fragment(4)).unwrap();
    }
}
