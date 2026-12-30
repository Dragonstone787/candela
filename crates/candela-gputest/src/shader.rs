//! The loads' compute shaders, written with [`crate::spirv`]: the program
//! `kernel.rs` describes ([`build`]) and the full-power ones of `power.rs`
//! ([`build_power`]), in SPIR-V 1.3 for Vulkan 1.1.
//!
//! Bindings (set 0): 0 the result buffer (counters, then both copies' results),
//! 1 the memory buffer. Push constants: [`crate::kernel::Push`], twelve words.
//! Workgroups of [`crate::kernel::GROUP`] invocations.
//!
//! The integer chain here must stay the exact twin of [`crate::kernel::int_chain`]:
//! the lavapipe test and every reference (`check::take_reference`) compare the
//! two.

use crate::kernel::{
    ADDR_MUL, CHAIN_MUL, CHAIN_SALT, FLOAT_CHAINS, GATHER_EVERY, GOLD, GROUP, MIX_MUL, MIX_SALT, MODE_COMPUTE, MODE_FILL,
    MODE_VERIFY, SEED_SALT, STATS_WORDS, TAG_SALT,
};
use crate::power::{BLOCK_WORDS, Mix};
use crate::spirv::{Module, en, op};
use std::cell::Cell;

/// The entry point's name.
pub const ENTRY: &str = "main";

/// The push constants' members, by name (their order in [`crate::kernel::Push`]).
#[derive(Clone, Copy)]
enum P {
    Mode = 0,
    Jobs,
    Capacity,
    Iters,
    Seed,
    Tag,
    Gather,
    Pass,
    Mask,
    Flip,
    Threads,
    Words,
}

/// The types and globals the code uses.
struct Ctx {
    u32: u32,
    f32: u32,
    bool: u32,
    i32: u32,
    out: u32,
    mem: u32,
    pc: u32,
    ptr_sb_u32: u32,
    ptr_pc_u32: u32,
}

/// Shorthands over [`Module`] for 32-bit unsigned math.
struct W<'a> {
    m: &'a mut Module,
    c: &'a Ctx,
}

impl W<'_> {
    fn k(&mut self, v: u32) -> u32 {
        self.m.constant(self.c.u32, v)
    }
    fn kf(&mut self, v: f32) -> u32 {
        self.m.constant(self.c.f32, v.to_bits())
    }
    fn bin(&mut self, opcode: u16, a: u32, b: u32) -> u32 {
        self.m.op(opcode, self.c.u32, &[a, b])
    }
    fn add(&mut self, a: u32, b: u32) -> u32 {
        self.bin(op::I_ADD, a, b)
    }
    fn sub(&mut self, a: u32, b: u32) -> u32 {
        self.bin(op::I_SUB, a, b)
    }
    fn mul(&mut self, a: u32, b: u32) -> u32 {
        self.bin(op::I_MUL, a, b)
    }
    fn xor(&mut self, a: u32, b: u32) -> u32 {
        self.bin(op::BITWISE_XOR, a, b)
    }
    fn and(&mut self, a: u32, b: u32) -> u32 {
        self.bin(op::BITWISE_AND, a, b)
    }
    fn or(&mut self, a: u32, b: u32) -> u32 {
        self.bin(op::BITWISE_OR, a, b)
    }
    fn shr(&mut self, a: u32, n: u32) -> u32 {
        let n = self.k(n);
        self.bin(op::SHIFT_RIGHT_LOGICAL, a, n)
    }
    fn shl(&mut self, a: u32, n: u32) -> u32 {
        let n = self.k(n);
        self.bin(op::SHIFT_LEFT_LOGICAL, a, n)
    }
    fn mulk(&mut self, a: u32, v: u32) -> u32 {
        let k = self.k(v);
        self.mul(a, k)
    }
    fn addk(&mut self, a: u32, v: u32) -> u32 {
        let k = self.k(v);
        self.add(a, k)
    }
    fn xork(&mut self, a: u32, v: u32) -> u32 {
        let k = self.k(v);
        self.xor(a, k)
    }
    fn cmp(&mut self, opcode: u16, a: u32, b: u32) -> u32 {
        self.m.op(opcode, self.c.bool, &[a, b])
    }
    fn select(&mut self, cond: u32, a: u32, b: u32) -> u32 {
        self.m.op(op::SELECT, self.c.u32, &[cond, a, b])
    }
    fn and_b(&mut self, a: u32, b: u32) -> u32 {
        self.m.op(op::LOGICAL_AND, self.c.bool, &[a, b])
    }
    fn fbin(&mut self, opcode: u16, a: u32, b: u32) -> u32 {
        self.m.op(opcode, self.c.f32, &[a, b])
    }
    fn load(&mut self, ty: u32, ptr: u32) -> u32 {
        self.m.op(op::LOAD, ty, &[ptr])
    }
    fn store(&mut self, ptr: u32, v: u32) {
        self.m.op0(op::STORE, &[ptr, v]);
    }
    /// A push constant.
    fn param(&mut self, p: P) -> u32 {
        let idx = self.m.constant(self.c.i32, p as u32);
        let ptr = self.m.op(op::ACCESS_CHAIN, self.c.ptr_pc_u32, &[self.c.pc, idx]);
        self.load(self.c.u32, ptr)
    }
    /// A pointer to word `index` of buffer `var`.
    fn elem(&mut self, var: u32, index: u32) -> u32 {
        let zero = self.m.constant(self.c.i32, 0);
        self.m.op(op::ACCESS_CHAIN, self.c.ptr_sb_u32, &[var, zero, index])
    }
    /// [`crate::kernel::hash32`].
    fn hash32(&mut self, x: u32) -> u32 {
        let t = self.shr(x, 16);
        let x = self.xor(x, t);
        let x = self.mulk(x, 0x7FEB_352D);
        let t = self.shr(x, 15);
        let x = self.xor(x, t);
        let x = self.mulk(x, 0x846C_A68B);
        let t = self.shr(x, 16);
        self.xor(x, t)
    }
    /// [`crate::kernel::pattern`].
    fn pattern(&mut self, addr: u32, pass: u32) -> u32 {
        let pg = self.mulk(pass, GOLD);
        let a = self.xor(addr, pg);
        let p = self.hash32(a);
        let one = self.k(1);
        let odd = self.and(pass, one);
        let zero = self.k(0);
        let invert = self.sub(zero, odd);
        self.xor(p, invert)
    }
    /// [`crate::kernel::chain_step`].
    fn chain_step(&mut self, h: u32, k: u32) -> u32 {
        let h = self.mulk(h, CHAIN_MUL);
        let h = self.add(h, k);
        let t = self.shr(h, 15);
        let h = self.xor(h, t);
        let l = self.shl(h, 7);
        let r = self.shr(h, 25);
        self.or(l, r)
    }
    /// The top 24 bits of `u` as `from + span · [0, 1)`.
    fn unit_float(&mut self, u: u32, span: f32, from: f32) -> u32 {
        let top = self.shr(u, 8);
        let f = self.m.op(op::CONVERT_U_TO_F, self.c.f32, &[top]);
        let scale = self.kf(span / 16_777_216.0);
        let f = self.fbin(op::F_MUL, f, scale);
        let from = self.kf(from);
        self.fbin(op::F_ADD, f, from)
    }
    /// Writes job `j`'s two words of copy `copy`, tagged ([`crate::kernel::out_index`]).
    fn results(&mut self, j: u32, copy: u32, h: u32, mm: u32) {
        let tag = self.param(P::Tag);
        let tg = self.mulk(tag, GOLD);
        let tw = self.addk(tg, TAG_SALT);
        // Test only: one bit of job `flip − 1`'s second copy.
        let flip = self.param(P::Flip);
        let zero = self.k(0);
        let one = self.k(1);
        let set = self.cmp(op::I_NOT_EQUAL, flip, zero);
        let is_second = self.cmp(op::I_EQUAL, copy, one);
        let j1 = self.addk(j, 1);
        let this_job = self.cmp(op::I_EQUAL, j1, flip);
        let a = self.and_b(set, is_second);
        let hit = self.and_b(a, this_job);
        let bit = self.select(hit, one, zero);
        let h = self.xor(h, bit);
        let capacity = self.param(P::Capacity);
        let cc = self.mul(copy, capacity);
        let slot = self.add(cc, j);
        let s2 = self.shl(slot, 1);
        let base = self.addk(s2, STATS_WORDS as u32);
        let base1 = self.addk(base, 1);
        let ho = self.xor(h, tw);
        let mo = self.xor(mm, tw);
        let p0 = self.elem(self.c.out, base);
        self.store(p0, ho);
        let p1 = self.elem(self.c.out, base1);
        self.store(p1, mo);
    }
}

/// A module with the types, buffers, push constants and entry point both
/// programs share, ready for its function's code.
struct Start {
    m: Module,
    c: Ctx,
    void: u32,
    func: u32,
    func_ty: u32,
    first: u32,
    v3u: u32,
    /// The invocation's id.
    gid: u32,
    ptr_fn_u32: u32,
    ptr_fn_f32: u32,
}

fn start() -> Start {
    let mut m = Module::new();
    m.capability(en::CAPABILITY_SHADER);
    m.memory_model();

    let void = m.global(op::TYPE_VOID, &[]);
    let bool_ = m.global(op::TYPE_BOOL, &[]);
    let u32_ = m.global(op::TYPE_INT, &[32, 0]);
    let i32_ = m.global(op::TYPE_INT, &[32, 1]);
    let f32_ = m.global(op::TYPE_FLOAT, &[32]);
    let v3u = m.global(op::TYPE_VECTOR, &[u32_, 3]);
    let func_ty = m.global(op::TYPE_FUNCTION, &[void]);

    // The invocation's id.
    let ptr_in_v3u = m.pointer(en::STORAGE_INPUT, v3u);
    let gid = m.global_typed(op::VARIABLE, ptr_in_v3u, &[en::STORAGE_INPUT]);
    m.decorate(gid, en::DECO_BUILT_IN, &[en::BUILT_IN_GLOBAL_INVOCATION_ID]);

    // The two buffers: a block of one runtime array of words each.
    let rta = m.global(op::TYPE_RUNTIME_ARRAY, &[u32_]);
    m.decorate(rta, en::DECO_ARRAY_STRIDE, &[4]);
    let buffer = |m: &mut Module, binding: u32| {
        let block = m.global(op::TYPE_STRUCT, &[rta]);
        m.decorate(block, en::DECO_BLOCK, &[]);
        m.member_decorate(block, 0, en::DECO_OFFSET, &[0]);
        let ptr = m.pointer(en::STORAGE_STORAGE_BUFFER, block);
        let var = m.global_typed(op::VARIABLE, ptr, &[en::STORAGE_STORAGE_BUFFER]);
        m.decorate(var, en::DECO_DESCRIPTOR_SET, &[0]);
        m.decorate(var, en::DECO_BINDING, &[binding]);
        var
    };
    let out = buffer(&mut m, 0);
    let mem = buffer(&mut m, 1);
    let ptr_sb_u32 = m.pointer(en::STORAGE_STORAGE_BUFFER, u32_);

    // The push constants: twelve words.
    let members = [u32_; 12];
    let params = m.global(op::TYPE_STRUCT, &members);
    m.decorate(params, en::DECO_BLOCK, &[]);
    for i in 0..12 {
        m.member_decorate(params, i, en::DECO_OFFSET, &[4 * i]);
    }
    let ptr_pc = m.pointer(en::STORAGE_PUSH_CONSTANT, params);
    let pc = m.global_typed(op::VARIABLE, ptr_pc, &[en::STORAGE_PUSH_CONSTANT]);
    let ptr_pc_u32 = m.pointer(en::STORAGE_PUSH_CONSTANT, u32_);

    let ptr_fn_u32 = m.pointer(en::STORAGE_FUNCTION, u32_);
    let ptr_fn_f32 = m.pointer(en::STORAGE_FUNCTION, f32_);

    let func = m.id();
    let first = m.id();
    m.entry_point(func, ENTRY, &[gid], [GROUP, 1, 1]);

    let c = Ctx { u32: u32_, f32: f32_, bool: bool_, i32: i32_, out, mem, pc, ptr_sb_u32, ptr_pc_u32 };
    Start { m, c, void, func, func_ty, first, v3u, gid, ptr_fn_u32, ptr_fn_f32 }
}

/// The compute load's SPIR-V words.
pub fn build() -> Vec<u32> {
    let Start { mut m, c, void, func, func_ty, first, v3u, gid, ptr_fn_u32, ptr_fn_f32 } = start();
    // The function's variables.
    let v_h = m.local(ptr_fn_u32);
    let v_m = m.local(ptr_fn_u32);
    let v_k = m.local(ptr_fn_u32);
    let v_w = m.local(ptr_fn_u32);
    let v_bad = m.local(ptr_fn_u32);
    let v_xr = m.local(ptr_fn_u32);
    let v_x: Vec<u32> = (0..FLOAT_CHAINS).map(|_| m.local(ptr_fn_f32)).collect();

    let mut w = W { m: &mut m, c: &c };
    let ids = w.m.op(op::LOAD, v3u, &[gid]);
    let g = w.m.op(op::COMPOSITE_EXTRACT, c.u32, &[ids, 0]);
    let mode = w.param(P::Mode);

    // ── Compute ──
    let mode_compute = w.k(MODE_COMPUTE);
    let is_compute = w.cmp(op::I_EQUAL, mode, mode_compute);
    w.m.if_then(is_compute, |m| {
        let mut w = W { m, c: &c };
        let jobs = w.param(P::Jobs);
        let both = w.add(jobs, jobs);
        let inside = w.cmp(op::U_LESS_THAN, g, both);
        w.m.if_then(inside, |m| {
            let mut w = W { m, c: &c };
            let second = w.cmp(op::U_GREATER_THAN_EQUAL, g, jobs);
            let (one, zero) = (w.k(1), w.k(0));
            let copy = w.select(second, one, zero);
            let back = w.mul(copy, jobs);
            let j = w.sub(g, back);
            let seed = w.param(P::Seed);
            let salted = w.addk(seed, SEED_SALT);
            let s1 = w.hash32(salted);
            let start = w.xor(j, s1);
            let h0 = w.hash32(start);
            w.store(v_h, h0);
            let m0 = w.xork(h0, MIX_SALT);
            w.store(v_m, m0);
            // The float chains' starts: x in [0.1, 0.9), r in [3.92, 3.99).
            let mut rs = Vec::new();
            for (i, &vx) in v_x.iter().enumerate() {
                let salt = CHAIN_SALT.wrapping_mul(i as u32 + 1);
                let mixed = w.xork(h0, salt);
                let u = w.hash32(mixed);
                let top = w.shr(u, 8);
                let f = w.m.op(op::CONVERT_U_TO_F, c.f32, &[top]);
                let scale = w.kf(0.8 / 16_777_216.0);
                let f = w.fbin(op::F_MUL, f, scale);
                let tenth = w.kf(0.1);
                let x = w.fbin(op::F_ADD, f, tenth);
                w.store(vx, x);
                let ug = w.mulk(u, GOLD);
                let top = w.shr(ug, 8);
                let f = w.m.op(op::CONVERT_U_TO_F, c.f32, &[top]);
                let scale = w.kf(0.07 / 16_777_216.0);
                let f = w.fbin(op::F_MUL, f, scale);
                let base = w.kf(3.92);
                rs.push(w.fbin(op::F_ADD, f, base));
            }
            let zero = w.k(0);
            w.store(v_k, zero);
            let iters = w.param(P::Iters);
            let gather = w.param(P::Gather);
            let mask = w.param(P::Mask);
            let pass = w.param(P::Pass);
            // The step counter as the condition's block loaded it (it dominates
            // the body).
            let k_now = Cell::new(0);
            w.m.while_loop(
                |m| {
                    let mut w = W { m, c: &c };
                    k_now.set(w.load(c.u32, v_k));
                    w.cmp(op::U_LESS_THAN, k_now.get(), iters)
                },
                |m| {
                    let mut w = W { m, c: &c };
                    let k = k_now.get();
                    // The float chains: x = r·x·(1 − x).
                    let one_f = w.kf(1.0);
                    let mut xs = Vec::new();
                    for (i, &vx) in v_x.iter().enumerate() {
                        let x = w.load(c.f32, vx);
                        let t = w.fbin(op::F_SUB, one_f, x);
                        let y = w.fbin(op::F_MUL, rs[i], x);
                        let x = w.fbin(op::F_MUL, y, t);
                        w.store(vx, x);
                        xs.push(x);
                    }
                    // The integer chain's step (kernel::chain_step).
                    let h = w.load(c.u32, v_h);
                    let h = w.chain_step(h, k);
                    w.store(v_h, h);
                    // Memory traffic: fold in the difference from the pattern.
                    let zero = w.k(0);
                    let on = w.cmp(op::I_NOT_EQUAL, gather, zero);
                    let every = w.k(GATHER_EVERY - 1);
                    let low = w.and(k, every);
                    let due = w.cmp(op::I_EQUAL, low, zero);
                    let read = w.and_b(on, due);
                    w.m.if_then(read, |m| {
                        let mut w = W { m, c: &c };
                        let jm = w.mulk(j, ADDR_MUL);
                        let jk = w.add(jm, k);
                        let js = w.xor(jk, s1);
                        let hashed = w.hash32(js);
                        let a = w.and(hashed, mask);
                        let p = w.elem(c.mem, a);
                        let v = w.load(c.u32, p);
                        let want = w.pattern(a, pass);
                        let d = w.xor(v, want);
                        let h = w.load(c.u32, v_h);
                        let h = w.xor(h, d);
                        w.store(v_h, h);
                    });
                    // The float bits into the mixing chain.
                    let mut mm = w.load(c.u32, v_m);
                    for x in xs {
                        let bits = w.m.op(op::BITCAST, c.u32, &[x]);
                        let t = w.xor(mm, bits);
                        mm = w.mulk(t, MIX_MUL);
                    }
                    w.store(v_m, mm);
                },
                |m| {
                    let mut w = W { m, c: &c };
                    let k = w.load(c.u32, v_k);
                    let k1 = w.addk(k, 1);
                    w.store(v_k, k1);
                },
            );
            let mut w = W { m: w.m, c: &c };
            let h = w.load(c.u32, v_h);
            let mm = w.load(c.u32, v_m);
            w.results(j, copy, h, mm);
        });
    });

    // ── Fill ──
    let mode_fill = w.k(MODE_FILL);
    let is_fill = w.cmp(op::I_EQUAL, mode, mode_fill);
    w.m.if_then(is_fill, |m| {
        let mut w = W { m, c: &c };
        let words = w.param(P::Words);
        let threads = w.param(P::Threads);
        let pass = w.param(P::Pass);
        w.store(v_w, g);
        let at = Cell::new(0);
        w.m.while_loop(
            |m| {
                let mut w = W { m, c: &c };
                at.set(w.load(c.u32, v_w));
                w.cmp(op::U_LESS_THAN, at.get(), words)
            },
            |m| {
                let mut w = W { m, c: &c };
                let p = w.pattern(at.get(), pass);
                let ptr = w.elem(c.mem, at.get());
                w.store(ptr, p);
            },
            |m| {
                let mut w = W { m, c: &c };
                let x = w.load(c.u32, v_w);
                let next = w.add(x, threads);
                w.store(v_w, next);
            },
        );
    });

    // ── Verify ──
    let mode_verify = w.k(MODE_VERIFY);
    let is_verify = w.cmp(op::I_EQUAL, mode, mode_verify);
    w.m.if_then(is_verify, |m| {
        let mut w = W { m, c: &c };
        let words = w.param(P::Words);
        let threads = w.param(P::Threads);
        let pass = w.param(P::Pass);
        let zero = w.k(0);
        w.store(v_w, g);
        w.store(v_bad, zero);
        w.store(v_xr, zero);
        let at = Cell::new(0);
        w.m.while_loop(
            |m| {
                let mut w = W { m, c: &c };
                at.set(w.load(c.u32, v_w));
                w.cmp(op::U_LESS_THAN, at.get(), words)
            },
            |m| {
                let mut w = W { m, c: &c };
                let ptr = w.elem(c.mem, at.get());
                let v = w.load(c.u32, ptr);
                let want = w.pattern(at.get(), pass);
                let d = w.xor(v, want);
                let zero = w.k(0);
                let one = w.k(1);
                let wrong = w.cmp(op::I_NOT_EQUAL, d, zero);
                let n = w.select(wrong, one, zero);
                let bad = w.load(c.u32, v_bad);
                let bad = w.add(bad, n);
                w.store(v_bad, bad);
                let xr = w.load(c.u32, v_xr);
                let xr = w.or(xr, d);
                w.store(v_xr, xr);
            },
            |m| {
                let mut w = W { m, c: &c };
                let x = w.load(c.u32, v_w);
                let next = w.add(x, threads);
                w.store(v_w, next);
            },
        );
        let mut w = W { m: w.m, c: &c };
        // Test only: one wrong word, counted by the first invocation.
        let flip = w.param(P::Flip);
        let zero = w.k(0);
        let one = w.k(1);
        let set = w.cmp(op::I_NOT_EQUAL, flip, zero);
        let first_one = w.cmp(op::I_EQUAL, g, zero);
        let hit = w.and_b(set, first_one);
        let inj = w.select(hit, one, zero);
        let bad = w.load(c.u32, v_bad);
        let bad = w.add(bad, inj);
        let xr = w.load(c.u32, v_xr);
        let xr = w.or(xr, inj);
        let any = w.cmp(op::I_NOT_EQUAL, bad, zero);
        w.m.if_then(any, |m| {
            let mut w = W { m, c: &c };
            let scope = w.k(en::SCOPE_DEVICE);
            let sem = w.k(en::SEMANTICS_RELAXED);
            let zero = w.k(0);
            let one = w.k(1);
            let p0 = w.elem(c.out, zero);
            w.m.op(op::ATOMIC_I_ADD, c.u32, &[p0, scope, sem, bad]);
            let p1 = w.elem(c.out, one);
            w.m.op(op::ATOMIC_OR, c.u32, &[p1, scope, sem, xr]);
        });
    });

    m.finish(void, func, func_ty, first)
}

/// The full-power load's SPIR-V words (`power.rs`): the program of mix `mix`,
/// with the same bindings, push constants and results as [`build`]'s.
pub fn build_power(mix: Mix) -> Vec<u32> {
    let Start { mut m, c, void, func, func_ty, first, v3u, gid, ptr_fn_u32, ptr_fn_f32 } = start();
    let v_h = m.local(ptr_fn_u32);
    let v_m = m.local(ptr_fn_u32);
    let v_k = m.local(ptr_fn_u32);
    let v_x: Vec<u32> = (0..mix.chains).map(|_| m.local(ptr_fn_f32)).collect();

    let mut w = W { m: &mut m, c: &c };
    let ids = w.m.op(op::LOAD, v3u, &[gid]);
    let g = w.m.op(op::COMPOSITE_EXTRACT, c.u32, &[ids, 0]);
    let jobs = w.param(P::Jobs);
    let both = w.add(jobs, jobs);
    let inside = w.cmp(op::U_LESS_THAN, g, both);
    w.m.if_then(inside, |m| {
        let mut w = W { m, c: &c };
        let second = w.cmp(op::U_GREATER_THAN_EQUAL, g, jobs);
        let (one, zero) = (w.k(1), w.k(0));
        let copy = w.select(second, one, zero);
        let back = w.mul(copy, jobs);
        let j = w.sub(g, back);
        let seed = w.param(P::Seed);
        let salted = w.addk(seed, SEED_SALT);
        let s1 = w.hash32(salted);
        let start = w.xor(j, s1);
        let h0 = w.hash32(start);
        w.store(v_h, h0);
        let m0 = w.xork(h0, MIX_SALT);
        w.store(v_m, m0);
        // The float chains' starts: x in [-0.8, 0.8), c in (-1.98, -1.88].
        let mut cs = Vec::new();
        for (i, &vx) in v_x.iter().enumerate() {
            let salt = CHAIN_SALT.wrapping_mul(i as u32 + 1);
            let mixed = w.xork(h0, salt);
            let u = w.hash32(mixed);
            let x = w.unit_float(u, 1.6, -0.8);
            w.store(vx, x);
            let ug = w.mulk(u, GOLD);
            cs.push(w.unit_float(ug, -0.1, -1.88));
        }
        // The workgroup's block of memory, and this invocation's place in it.
        let group = w.shr(g, GROUP.trailing_zeros());
        let base = w.mulk(group, ADDR_MUL);
        let inside_group = w.k(GROUP - 1);
        let place = w.and(g, inside_group);
        w.store(v_k, zero);
        let iters = w.param(P::Iters);
        let mask = w.param(P::Mask);
        let blocks = w.k(!(BLOCK_WORDS - 1));
        let block_mask = w.and(mask, blocks);
        let pass = w.param(P::Pass);
        let k_now = Cell::new(0);
        w.m.while_loop(
            |m| {
                let mut w = W { m, c: &c };
                k_now.set(w.load(c.u32, v_k));
                w.cmp(op::U_LESS_THAN, k_now.get(), iters)
            },
            |m| {
                let mut w = W { m, c: &c };
                let k = k_now.get();
                // The float chains: x = x·x + c, `unroll` steps of each.
                let mut xs: Vec<u32> = v_x.iter().map(|&vx| w.load(c.f32, vx)).collect();
                for _ in 0..mix.unroll {
                    for (x, &c0) in xs.iter_mut().zip(&cs) {
                        let sq = w.fbin(op::F_MUL, *x, *x);
                        *x = w.fbin(op::F_ADD, sq, c0);
                    }
                }
                for (&vx, &x) in v_x.iter().zip(&xs) {
                    w.store(vx, x);
                }
                // The integer chain's step (kernel::chain_step), with the
                // differences of the memory read from its pattern.
                let h = w.load(c.u32, v_h);
                let mut h = w.chain_step(h, k);
                let gk = w.add(base, k);
                let gs = w.xor(gk, s1);
                let hashed = w.hash32(gs);
                let block = w.and(hashed, block_mask);
                for r in 0..mix.reads {
                    let at = w.addk(place, r * GROUP);
                    let a = w.or(block, at);
                    let p = w.elem(c.mem, a);
                    let v = w.load(c.u32, p);
                    let want = w.pattern(a, pass);
                    let d = w.xor(v, want);
                    h = w.xor(h, d);
                }
                w.store(v_h, h);
                // The float bits into the mixing chain.
                let mut mm = w.load(c.u32, v_m);
                for x in xs {
                    let bits = w.m.op(op::BITCAST, c.u32, &[x]);
                    let t = w.xor(mm, bits);
                    mm = w.mulk(t, MIX_MUL);
                }
                w.store(v_m, mm);
            },
            |m| {
                let mut w = W { m, c: &c };
                let k = w.load(c.u32, v_k);
                let k1 = w.addk(k, 1);
                w.store(v_k, k1);
            },
        );
        let mut w = W { m: w.m, c: &c };
        let h = w.load(c.u32, v_h);
        let mm = w.load(c.u32, v_m);
        w.results(j, copy, h, mm);
    });
    m.finish(void, func, func_ty, first)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spirv::{MAGIC, VERSION_1_3, instructions};

    #[test]
    fn the_modules_are_well_formed_spirv() {
        well_formed(&build());
        for m in crate::power::MIXES {
            well_formed(&build_power(m));
        }
    }

    fn well_formed(words: &[u32]) {
        assert_eq!(crate::spirv::check_module(words), Ok(()));
        assert_eq!(&words[..3], &[MAGIC, VERSION_1_3, 0]);
        let bound = words[3];
        let list = instructions(words).expect("every word count fits");
        // The sections in SPIR-V's order.
        let order = |opcode: u16| list.iter().position(|(o, _)| *o == opcode).unwrap();
        assert!(order(op::CAPABILITY) < order(op::MEMORY_MODEL));
        assert!(order(op::MEMORY_MODEL) < order(op::ENTRY_POINT));
        assert!(order(op::ENTRY_POINT) < order(op::EXECUTION_MODE));
        assert!(order(op::EXECUTION_MODE) < order(op::DECORATE));
        assert!(order(op::DECORATE) < order(op::TYPE_VOID));
        assert!(order(op::CONSTANT) < order(op::FUNCTION));
        assert_eq!(list.last().unwrap().0, op::FUNCTION_END);
        // Every id defined once, all below the bound.
        let mut defined = std::collections::HashSet::new();
        for (opcode, ops) in &list {
            let result = match *opcode {
                op::TYPE_VOID | op::TYPE_BOOL | op::TYPE_INT | op::TYPE_FLOAT | op::TYPE_VECTOR | op::TYPE_RUNTIME_ARRAY
                | op::TYPE_STRUCT | op::TYPE_POINTER | op::TYPE_FUNCTION | op::LABEL => Some(ops[0]),
                op::CONSTANT | op::VARIABLE | op::FUNCTION | op::LOAD | op::ACCESS_CHAIN | op::COMPOSITE_EXTRACT
                | op::I_ADD | op::I_SUB | op::I_MUL | op::F_ADD | op::F_SUB | op::F_MUL | op::BITWISE_AND
                | op::BITWISE_OR | op::BITWISE_XOR | op::SHIFT_LEFT_LOGICAL | op::SHIFT_RIGHT_LOGICAL | op::SELECT
                | op::I_EQUAL | op::I_NOT_EQUAL | op::U_LESS_THAN | op::U_GREATER_THAN_EQUAL | op::LOGICAL_AND
                | op::BITCAST | op::CONVERT_U_TO_F | op::ATOMIC_I_ADD | op::ATOMIC_OR => Some(ops[1]),
                _ => None,
            };
            if let Some(id) = result {
                assert!(id > 0 && id < bound, "id {id} of opcode {opcode}");
                assert!(defined.insert(id), "id {id} defined twice (opcode {opcode})");
            }
        }
        // Every block ends in a branch or return before the next label.
        let mut open = false;
        for (opcode, _) in &list {
            match *opcode {
                op::LABEL => {
                    assert!(!open, "a block without an end");
                    open = true;
                }
                op::BRANCH | op::BRANCH_CONDITIONAL | op::RETURN => open = false,
                _ => {}
            }
        }
        // Variables of the function come first in its first block.
        let f = list.iter().position(|(o, _)| *o == op::FUNCTION).unwrap();
        assert_eq!(list[f + 1].0, op::LABEL);
        let after = list[f + 2..].iter().skip_while(|(o, _)| *o == op::VARIABLE);
        assert!(list[f + 2].0 == op::VARIABLE && after.clone().all(|(o, _)| *o != op::VARIABLE));
        // The entry point names `main` and the invocation id.
        let entry = list.iter().find(|(o, _)| *o == op::ENTRY_POINT).unwrap().1;
        assert_eq!(entry[0], en::MODEL_GL_COMPUTE);
        assert_eq!(entry[2], u32::from_le_bytes(*b"main"));
    }

    #[test]
    fn it_is_the_same_every_time() {
        assert_eq!(build(), build());
    }
}
