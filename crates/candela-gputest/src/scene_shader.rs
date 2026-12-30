//! The rendered and ray-traced loads' shaders, written with [`crate::spirv`]
//! like the compute load's (`shader.rs`): no shader compiler, no file, the
//! constants from the same Rust items the rest of the crate uses.
//!
//! - [`scene_vertex`], [`scene_fragment`]: the rendered scene (`scene.rs`).
//!   Vertex inputs at locations 0 (position) and 1 (u, v, shade, alpha); the
//!   fragment shader samples the textures at set 0, bindings 0 and 1, and writes
//!   the colour (location 0) and the hash word (location 1); push constants
//!   [`crate::scene::ScenePush`].
//! - [`compare`]: the picture check, a compute shader: set 0 binding 0 the
//!   counters, 1 the frame, 2 the references; push constants
//!   [`crate::scene::ComparePush`]. One atomic per invocation at most, never per
//!   word (description 5.1, A), so a badly failing card can't stall it.
//! - [`rays`]: the ray tracer, a compute shader with ray queries (SPIR-V 1.4,
//!   the ray query extension): set 0 binding 0 the acceleration structure, 1
//!   the frame; push constants [`crate::scene::RayPush`].

use crate::kernel::{CHAIN_MUL, GOLD, GROUP};
use crate::spirv::{Module, VERSION_1_4, en, op};
use std::cell::Cell;

/// Every entry point's name.
pub const ENTRY: &str = "main";
/// Mixed into a fragment's hash before its inputs.
const FRAGMENT_SALT: u32 = 0x51ED_27A3;
/// Mixed into a missed ray's hash.
const MISS_SALT: u32 = 0x0BAD_F00D;
/// The ray tracer's camera: where it sits on the z axis.
pub const CAMERA_Z: f32 = -4.0;
/// The nearest and farthest a ray looks.
pub const RAY_T_MIN: f32 = 0.001;
pub const RAY_T_MAX: f32 = 100.0;

/// The types every module declares.
struct Ty {
    void: u32,
    bool: u32,
    u32: u32,
    i32: u32,
    f32: u32,
    v2f: u32,
    v3f: u32,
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
    let v3f = m.global(op::TYPE_VECTOR, &[f32_, 3]);
    let v4f = m.global(op::TYPE_VECTOR, &[f32_, 4]);
    let v3u = m.global(op::TYPE_VECTOR, &[u32_, 3]);
    let func = m.global(op::TYPE_FUNCTION, &[void]);
    Ty { void, bool: bool_, u32: u32_, i32: i32_, f32: f32_, v2f, v3f, v4f, v3u, func }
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
    fn f(&mut self, opcode: u16, a: u32, b: u32) -> u32 {
        self.m.op(opcode, self.t.f32, &[a, b])
    }
    fn uk(&mut self, opcode: u16, a: u32, v: u32) -> u32 {
        let k = self.k(v);
        self.u(opcode, a, k)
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
    fn as_float(&mut self, u: u32) -> u32 {
        self.m.op(op::CONVERT_U_TO_F, self.t.f32, &[u])
    }
    fn extract(&mut self, ty: u32, v: u32, i: u32) -> u32 {
        self.m.op(op::COMPOSITE_EXTRACT, ty, &[v, i])
    }
    /// [`crate::kernel::hash32`].
    fn hash32(&mut self, x: u32) -> u32 {
        let t = self.uk(op::SHIFT_RIGHT_LOGICAL, x, 16);
        let x = self.u(op::BITWISE_XOR, x, t);
        let x = self.uk(op::I_MUL, x, 0x7FEB_352D);
        let t = self.uk(op::SHIFT_RIGHT_LOGICAL, x, 15);
        let x = self.u(op::BITWISE_XOR, x, t);
        let x = self.uk(op::I_MUL, x, 0x846C_A68B);
        let t = self.uk(op::SHIFT_RIGHT_LOGICAL, x, 16);
        self.u(op::BITWISE_XOR, x, t)
    }
    /// [`crate::kernel::chain_step`] of `h ^ x`: a bijection of `h` for every
    /// `x` and `k`, so a difference in `x` is never lost.
    fn mix(&mut self, h: u32, x: u32, k: u32) -> u32 {
        let h = self.u(op::BITWISE_XOR, h, x);
        let h = self.uk(op::I_MUL, h, CHAIN_MUL);
        let h = self.u(op::I_ADD, h, k);
        let t = self.uk(op::SHIFT_RIGHT_LOGICAL, h, 15);
        let h = self.u(op::BITWISE_XOR, h, t);
        let l = self.uk(op::SHIFT_LEFT_LOGICAL, h, 7);
        let r = self.uk(op::SHIFT_RIGHT_LOGICAL, h, 25);
        self.u(op::BITWISE_OR, l, r)
    }
    /// Member `i` of push-constant block `pc` (all 32-bit words).
    fn param(&mut self, pc: u32, ptr_ty: u32, ty: u32, i: u32) -> u32 {
        let idx = self.m.constant(self.t.i32, i);
        let p = self.m.op(op::ACCESS_CHAIN, ptr_ty, &[pc, idx]);
        self.load(ty, p)
    }
    /// A pointer to word `index` of storage buffer `var`.
    fn elem(&mut self, ptr_ty: u32, var: u32, index: u32) -> u32 {
        let zero = self.m.constant(self.t.i32, 0);
        self.m.op(op::ACCESS_CHAIN, ptr_ty, &[var, zero, index])
    }
    /// `if flip == index + 1 && flip != 0 { h ^ 1 } else { h }` (test only).
    fn flipped(&mut self, h: u32, flip: u32, index: u32) -> u32 {
        let zero = self.k(0);
        let one = self.k(1);
        let set = self.cmp(op::I_NOT_EQUAL, flip, zero);
        let i1 = self.u(op::I_ADD, index, one);
        let here = self.cmp(op::I_EQUAL, i1, flip);
        let hit = self.m.op(op::LOGICAL_AND, self.t.bool, &[set, here]);
        let bit = self.select(hit, one, zero);
        self.u(op::BITWISE_XOR, h, bit)
    }
}

/// A push-constant block of `n` 32-bit words and its variable.
fn push_block(m: &mut Module, word_ty: u32, n: u32) -> (u32, u32) {
    let members = vec![word_ty; n as usize];
    let block = m.global(op::TYPE_STRUCT, &members);
    m.decorate(block, en::DECO_BLOCK, &[]);
    for i in 0..n {
        m.member_decorate(block, i, en::DECO_OFFSET, &[4 * i]);
    }
    let ptr = m.pointer(en::STORAGE_PUSH_CONSTANT, block);
    let var = m.global_typed(op::VARIABLE, ptr, &[en::STORAGE_PUSH_CONSTANT]);
    let word_ptr = m.pointer(en::STORAGE_PUSH_CONSTANT, word_ty);
    (var, word_ptr)
}

/// A storage buffer of words at set 0, `binding`.
fn storage_buffer(m: &mut Module, rta: u32, binding: u32) -> u32 {
    let block = m.global(op::TYPE_STRUCT, &[rta]);
    m.decorate(block, en::DECO_BLOCK, &[]);
    m.member_decorate(block, 0, en::DECO_OFFSET, &[0]);
    let ptr = m.pointer(en::STORAGE_STORAGE_BUFFER, block);
    let var = m.global_typed(op::VARIABLE, ptr, &[en::STORAGE_STORAGE_BUFFER]);
    m.decorate(var, en::DECO_DESCRIPTOR_SET, &[0]);
    m.decorate(var, en::DECO_BINDING, &[binding]);
    var
}

fn variable(m: &mut Module, storage: u32, ty: u32) -> u32 {
    let ptr = m.pointer(storage, ty);
    m.global_typed(op::VARIABLE, ptr, &[storage])
}

/// The scene's vertex shader: the position as it is, the attributes on, and
/// the triangle's index (vertex index / 3) as a flat integer.
pub fn scene_vertex() -> Vec<u32> {
    let mut m = Module::new();
    m.capability(en::CAPABILITY_SHADER);
    m.memory_model();
    let t = types(&mut m);
    let in_pos = variable(&mut m, en::STORAGE_INPUT, t.v4f);
    m.decorate(in_pos, en::DECO_LOCATION, &[0]);
    let in_attr = variable(&mut m, en::STORAGE_INPUT, t.v4f);
    m.decorate(in_attr, en::DECO_LOCATION, &[1]);
    let vidx = variable(&mut m, en::STORAGE_INPUT, t.i32);
    m.decorate(vidx, en::DECO_BUILT_IN, &[en::BUILT_IN_VERTEX_INDEX]);
    let out_pos = variable(&mut m, en::STORAGE_OUTPUT, t.v4f);
    m.decorate(out_pos, en::DECO_BUILT_IN, &[en::BUILT_IN_POSITION]);
    let out_attr = variable(&mut m, en::STORAGE_OUTPUT, t.v4f);
    m.decorate(out_attr, en::DECO_LOCATION, &[0]);
    let out_id = variable(&mut m, en::STORAGE_OUTPUT, t.u32);
    m.decorate(out_id, en::DECO_LOCATION, &[1]);
    m.decorate(out_id, en::DECO_FLAT, &[]);
    let (func, first) = (m.id(), m.id());
    m.entry(en::MODEL_VERTEX, func, ENTRY, &[in_pos, in_attr, vidx, out_pos, out_attr, out_id]);
    let mut b = B { m: &mut m, t: &t };
    let p = b.load(t.v4f, in_pos);
    b.store(out_pos, p);
    let a = b.load(t.v4f, in_attr);
    b.store(out_attr, a);
    let vi = b.load(t.i32, vidx);
    let vu = b.bits(vi);
    let id = b.uk(op::U_DIV, vu, 3);
    b.store(out_id, id);
    m.finish(t.void, func, t.func, first)
}

/// The scene's fragment shader: two texture samples (one at 2.37 times the
/// other's scale, so another mip level), a little colour math, the colour out
/// with the triangle's alpha, and the hash word: the triangle's index, then the
/// raw bits of u, v, both samples and the colour, each folded in with a
/// bijective step, then the frame's tag.
pub fn scene_fragment() -> Vec<u32> {
    let mut m = Module::new();
    m.capability(en::CAPABILITY_SHADER);
    m.memory_model();
    let t = types(&mut m);
    let in_attr = variable(&mut m, en::STORAGE_INPUT, t.v4f);
    m.decorate(in_attr, en::DECO_LOCATION, &[0]);
    let in_id = variable(&mut m, en::STORAGE_INPUT, t.u32);
    m.decorate(in_id, en::DECO_LOCATION, &[1]);
    m.decorate(in_id, en::DECO_FLAT, &[]);
    let frag = variable(&mut m, en::STORAGE_INPUT, t.v4f);
    m.decorate(frag, en::DECO_BUILT_IN, &[en::BUILT_IN_FRAG_COORD]);
    let out_color = variable(&mut m, en::STORAGE_OUTPUT, t.v4f);
    m.decorate(out_color, en::DECO_LOCATION, &[0]);
    let out_hash = variable(&mut m, en::STORAGE_OUTPUT, t.u32);
    m.decorate(out_hash, en::DECO_LOCATION, &[1]);
    // Two sampled 2D images (combined with their samplers).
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
    let (pc, pc_word) = push_block(&mut m, t.u32, 3);
    let (func, first) = (m.id(), m.id());
    m.entry(en::MODEL_FRAGMENT, func, ENTRY, &[in_attr, in_id, frag, out_color, out_hash]);
    m.mode(func, en::MODE_ORIGIN_UPPER_LEFT, &[]);
    let mut b = B { m: &mut m, t: &t };
    let a = b.load(t.v4f, in_attr);
    let u = b.extract(t.f32, a, 0);
    let v = b.extract(t.f32, a, 1);
    let shade = b.extract(t.f32, a, 2);
    let alpha = b.extract(t.f32, a, 3);
    let uv = b.m.op(op::COMPOSITE_CONSTRUCT, t.v2f, &[u, v]);
    let s0 = b.load(sampled, tex[0]);
    let t0 = b.m.op(op::IMAGE_SAMPLE_IMPLICIT_LOD, t.v4f, &[s0, uv]);
    let u2 = b.fk(op::F_MUL, u, 2.37);
    let u2 = b.fk(op::F_ADD, u2, 0.31);
    let v2 = b.fk(op::F_MUL, v, 2.37);
    let v2 = b.fk(op::F_ADD, v2, 0.17);
    let uv2 = b.m.op(op::COMPOSITE_CONSTRUCT, t.v2f, &[u2, v2]);
    let s1 = b.load(sampled, tex[1]);
    let t1 = b.m.op(op::IMAGE_SAMPLE_IMPLICIT_LOD, t.v4f, &[s1, uv2]);
    // c = t0·shade + t1·(1 − shade); c2 = c·c·0.5 + c·0.5.
    let one = b.kf(1.0);
    let rest = b.f(op::F_SUB, one, shade);
    let a0 = b.m.op(op::VECTOR_TIMES_SCALAR, t.v4f, &[t0, shade]);
    let a1 = b.m.op(op::VECTOR_TIMES_SCALAR, t.v4f, &[t1, rest]);
    let c = b.m.op(op::F_ADD, t.v4f, &[a0, a1]);
    let cc = b.m.op(op::F_MUL, t.v4f, &[c, c]);
    let half = b.kf(0.5);
    let cc = b.m.op(op::VECTOR_TIMES_SCALAR, t.v4f, &[cc, half]);
    let ch = b.m.op(op::VECTOR_TIMES_SCALAR, t.v4f, &[c, half]);
    let c2 = b.m.op(op::F_ADD, t.v4f, &[cc, ch]);
    let r = b.extract(t.f32, c2, 0);
    let g = b.extract(t.f32, c2, 1);
    let bl = b.extract(t.f32, c2, 2);
    let color = b.m.op(op::COMPOSITE_CONSTRUCT, t.v4f, &[r, g, bl, alpha]);
    b.store(out_color, color);
    // The hash word.
    let id = b.load(t.u32, in_id);
    let idg = b.uk(op::I_MUL, id, GOLD);
    let idg = b.uk(op::BITWISE_XOR, idg, FRAGMENT_SALT);
    let mut h = b.hash32(idg);
    let mut parts = vec![u, v];
    for sample in [t0, t1] {
        for i in 0..4 {
            parts.push(b.extract(t.f32, sample, i));
        }
    }
    parts.extend([r, g, bl]);
    for (k, x) in parts.into_iter().enumerate() {
        let xb = b.bits(x);
        let kk = b.k(k as u32);
        h = b.mix(h, xb, kk);
    }
    let tag = b.param(pc, pc_word, t.u32, 0);
    let h = b.u(op::BITWISE_XOR, h, tag);
    // Test only: one bit of one pixel's word.
    let fc = b.load(t.v4f, frag);
    let fx = b.extract(t.f32, fc, 0);
    let fy = b.extract(t.f32, fc, 1);
    let px = b.m.op(op::CONVERT_F_TO_U, t.u32, &[fx]);
    let py = b.m.op(op::CONVERT_F_TO_U, t.u32, &[fy]);
    let width = b.param(pc, pc_word, t.u32, 2);
    let row = b.u(op::I_MUL, py, width);
    let pixel = b.u(op::I_ADD, row, px);
    let flip = b.param(pc, pc_word, t.u32, 1);
    let h = b.flipped(h, flip, pixel);
    b.store(out_hash, h);
    m.finish(t.void, func, t.func, first)
}

/// The picture check: every word of the frame (untagged where it carries the
/// tag) against the reference; counts, or-ed bits and the first place go to the
/// counters with one atomic each per invocation, and invocation 0 leaves the
/// marker.
pub fn compare() -> Vec<u32> {
    let mut m = Module::new();
    m.capability(en::CAPABILITY_SHADER);
    m.memory_model();
    let t = types(&mut m);
    let gid = variable(&mut m, en::STORAGE_INPUT, t.v3u);
    m.decorate(gid, en::DECO_BUILT_IN, &[en::BUILT_IN_GLOBAL_INVOCATION_ID]);
    let rta = m.global(op::TYPE_RUNTIME_ARRAY, &[t.u32]);
    m.decorate(rta, en::DECO_ARRAY_STRIDE, &[4]);
    let counters = storage_buffer(&mut m, rta, 0);
    let frame = storage_buffer(&mut m, rta, 1);
    let refs = storage_buffer(&mut m, rta, 2);
    let sb_word = m.pointer(en::STORAGE_STORAGE_BUFFER, t.u32);
    let (pc, pc_word) = push_block(&mut m, t.u32, 7);
    let fn_u32 = m.pointer(en::STORAGE_FUNCTION, t.u32);
    let (func, first) = (m.id(), m.id());
    m.entry_point(func, ENTRY, &[gid], [GROUP, 1, 1]);
    let v_w = m.local(fn_u32);
    let v_bad = m.local(fn_u32);
    let v_bits = m.local(fn_u32);
    let v_first = m.local(fn_u32);
    let mut b = B { m: &mut m, t: &t };
    let ids = b.load(t.v3u, gid);
    let g = b.extract(t.u32, ids, 0);
    let words = b.param(pc, pc_word, t.u32, 0);
    let threads = b.param(pc, pc_word, t.u32, 1);
    let tag = b.param(pc, pc_word, t.u32, 2);
    let lo = b.param(pc, pc_word, t.u32, 3);
    let hi = b.param(pc, pc_word, t.u32, 4);
    let marker = b.param(pc, pc_word, t.u32, 5);
    let base = b.param(pc, pc_word, t.u32, 6);
    let zero = b.k(0);
    let none = b.k(u32::MAX);
    b.store(v_w, g);
    b.store(v_bad, zero);
    b.store(v_bits, zero);
    b.store(v_first, none);
    let at = Cell::new(0);
    b.m.while_loop(
        |m| {
            let mut b = B { m, t: &t };
            at.set(b.load(t.u32, v_w));
            b.cmp(op::U_LESS_THAN, at.get(), words)
        },
        |m| {
            let mut b = B { m, t: &t };
            let w = at.get();
            let p = b.elem(sb_word, frame, w);
            let f = b.load(t.u32, p);
            let above = b.cmp(op::U_GREATER_THAN_EQUAL, w, lo);
            let below = b.cmp(op::U_LESS_THAN, w, hi);
            let inside = b.m.op(op::LOGICAL_AND, t.bool, &[above, below]);
            let zero = b.k(0);
            let tx = b.select(inside, tag, zero);
            let f = b.u(op::BITWISE_XOR, f, tx);
            let ri = b.u(op::I_ADD, base, w);
            let rp = b.elem(sb_word, refs, ri);
            let r = b.load(t.u32, rp);
            let d = b.u(op::BITWISE_XOR, f, r);
            let wrong = b.cmp(op::I_NOT_EQUAL, d, zero);
            let one = b.k(1);
            let n = b.select(wrong, one, zero);
            let bad = b.load(t.u32, v_bad);
            let bad = b.u(op::I_ADD, bad, n);
            b.store(v_bad, bad);
            let bits = b.load(t.u32, v_bits);
            let bits = b.u(op::BITWISE_OR, bits, d);
            b.store(v_bits, bits);
            let none = b.k(u32::MAX);
            let cand = b.select(wrong, w, none);
            let first = b.load(t.u32, v_first);
            let lower = b.cmp(op::U_LESS_THAN, cand, first);
            let first = b.select(lower, cand, first);
            b.store(v_first, first);
        },
        |m| {
            let mut b = B { m, t: &t };
            let w = b.load(t.u32, v_w);
            let next = b.u(op::I_ADD, w, threads);
            b.store(v_w, next);
        },
    );
    let mut b = B { m: &mut m, t: &t };
    let bad = b.load(t.u32, v_bad);
    let zero = b.k(0);
    let any = b.cmp(op::I_NOT_EQUAL, bad, zero);
    b.m.if_then(any, |m| {
        let mut b = B { m, t: &t };
        let scope = b.k(en::SCOPE_DEVICE);
        let sem = b.k(en::SEMANTICS_RELAXED);
        let (c0, c1, c3) = (b.k(0), b.k(1), b.k(3));
        let bits = b.load(t.u32, v_bits);
        let first = b.load(t.u32, v_first);
        let p0 = b.elem(sb_word, counters, c0);
        b.m.op(op::ATOMIC_I_ADD, t.u32, &[p0, scope, sem, bad]);
        let p1 = b.elem(sb_word, counters, c1);
        b.m.op(op::ATOMIC_OR, t.u32, &[p1, scope, sem, bits]);
        let p3 = b.elem(sb_word, counters, c3);
        b.m.op(op::ATOMIC_U_MIN, t.u32, &[p3, scope, sem, first]);
    });
    let mut b = B { m: &mut m, t: &t };
    let zero = b.k(0);
    let lead = b.cmp(op::I_EQUAL, g, zero);
    b.m.if_then(lead, |m| {
        let mut b = B { m, t: &t };
        let c2 = b.k(2);
        let p2 = b.elem(sb_word, counters, c2);
        b.store(p2, marker);
    });
    m.finish(t.void, func, t.func, first)
}

/// The ray tracer: one invocation per pixel; a ray from the camera through
/// it, then `bounces − 1` more, each on from the last hit in a direction made
/// from the hash so far (or, after a miss, from the camera again, a little
/// off). Each hit's distance, instance, triangle and barycentrics are folded
/// into the pixel's word with bijective steps; the word gets the frame's tag.
pub fn rays() -> Vec<u32> {
    let mut m = Module::new();
    m.declare_version(VERSION_1_4);
    m.capability(en::CAPABILITY_SHADER);
    m.capability(en::CAPABILITY_RAY_QUERY);
    m.extension("SPV_KHR_ray_query");
    m.memory_model();
    let t = types(&mut m);
    let accel = m.global(op::TYPE_ACCELERATION_STRUCTURE, &[]);
    let query = m.global(op::TYPE_RAY_QUERY, &[]);
    let gid = variable(&mut m, en::STORAGE_INPUT, t.v3u);
    m.decorate(gid, en::DECO_BUILT_IN, &[en::BUILT_IN_GLOBAL_INVOCATION_ID]);
    let scene = variable(&mut m, en::STORAGE_UNIFORM_CONSTANT, accel);
    m.decorate(scene, en::DECO_DESCRIPTOR_SET, &[0]);
    m.decorate(scene, en::DECO_BINDING, &[0]);
    let rta = m.global(op::TYPE_RUNTIME_ARRAY, &[t.u32]);
    m.decorate(rta, en::DECO_ARRAY_STRIDE, &[4]);
    let out = storage_buffer(&mut m, rta, 1);
    let sb_word = m.pointer(en::STORAGE_STORAGE_BUFFER, t.u32);
    let (pc, pc_word) = push_block(&mut m, t.u32, 6);
    let fn_u32 = m.pointer(en::STORAGE_FUNCTION, t.u32);
    let fn_f32 = m.pointer(en::STORAGE_FUNCTION, t.f32);
    let fn_query = m.pointer(en::STORAGE_FUNCTION, query);
    let (func, first) = (m.id(), m.id());
    // SPIR-V 1.4: every global the entry point uses.
    m.entry_point(func, ENTRY, &[gid, scene, out, pc], [GROUP, 1, 1]);
    let v_h = m.local(fn_u32);
    let v_k = m.local(fn_u32);
    let o: Vec<u32> = (0..3).map(|_| m.local(fn_f32)).collect();
    let d: Vec<u32> = (0..3).map(|_| m.local(fn_f32)).collect();
    let rq = m.local(fn_query);
    let mut b = B { m: &mut m, t: &t };
    let ids = b.load(t.v3u, gid);
    let p = b.extract(t.u32, ids, 0);
    let width = b.param(pc, pc_word, t.u32, 0);
    let height = b.param(pc, pc_word, t.u32, 1);
    let pixels = b.u(op::I_MUL, width, height);
    let inside = b.cmp(op::U_LESS_THAN, p, pixels);
    b.m.if_then(inside, |m| {
        let mut b = B { m, t: &t };
        let bounces = b.param(pc, pc_word, t.u32, 2);
        let tag = b.param(pc, pc_word, t.u32, 3);
        let flip = b.param(pc, pc_word, t.u32, 4);
        let view = b.param(pc, pc_word, t.u32, 5);
        let x = b.u(op::U_MOD, p, width);
        let y = b.u(op::U_DIV, p, width);
        let vs = b.uk(op::I_MUL, view, GOLD);
        let vs = b.hash32(vs);
        let seed = b.u(op::BITWISE_XOR, p, vs);
        let h0 = b.hash32(seed);
        b.store(v_h, h0);
        // The camera ray: through the pixel, the picture 1 high at distance 1,
        // the view shifting it a little.
        let (fx, fy, fw, fh) = (b.as_float(x), b.as_float(y), b.as_float(width), b.as_float(height));
        let half_w = b.fk(op::F_MUL, fw, 0.5);
        let half_h = b.fk(op::F_MUL, fh, 0.5);
        let vf = b.as_float(view);
        let shift = b.fk(op::F_MUL, vf, 0.05);
        let cx = b.f(op::F_SUB, fx, half_w);
        let cx = b.m.op(op::F_DIV, t.f32, &[cx, fh]);
        let cam_x = b.f(op::F_ADD, cx, shift);
        let cy = b.f(op::F_SUB, fy, half_h);
        let cam_y = b.m.op(op::F_DIV, t.f32, &[cy, fh]);
        let (zero_f, cam_z, one_f) = (b.kf(0.0), b.kf(CAMERA_Z), b.kf(1.0));
        let cam_o = [zero_f, zero_f, cam_z];
        for (&var, &val) in o.iter().zip(&cam_o) {
            b.store(var, val);
        }
        b.store(d[0], cam_x);
        b.store(d[1], cam_y);
        b.store(d[2], one_f);
        let zero = b.k(0);
        b.store(v_k, zero);
        let k_now = Cell::new(0);
        b.m.while_loop(
            |m| {
                let mut b = B { m, t: &t };
                k_now.set(b.load(t.u32, v_k));
                b.cmp(op::U_LESS_THAN, k_now.get(), bounces)
            },
            |m| {
                let mut b = B { m, t: &t };
                let k = k_now.get();
                let ov: Vec<u32> = o.iter().map(|&v| b.load(t.f32, v)).collect();
                let dv: Vec<u32> = d.iter().map(|&v| b.load(t.f32, v)).collect();
                let origin = b.m.op(op::COMPOSITE_CONSTRUCT, t.v3f, &ov);
                let dir = b.m.op(op::COMPOSITE_CONSTRUCT, t.v3f, &dv);
                let a = b.load(accel, scene);
                let flags = b.k(en::RAY_FLAGS_OPAQUE);
                let mask = b.k(0xFF);
                let (tmin, tmax) = (b.kf(RAY_T_MIN), b.kf(RAY_T_MAX));
                b.m.op0(op::RAY_QUERY_INITIALIZE, &[rq, a, flags, mask, origin, tmin, dir, tmax]);
                // Every geometry is opaque: proceeding to the end commits the closest hit.
                b.m.while_loop(|m| m.op(op::RAY_QUERY_PROCEED, t.bool, &[rq]), |_| {}, |_| {});
                let mut b = B { m: b.m, t: &t };
                let committed = b.k(en::RAY_QUERY_COMMITTED);
                let kind = b.m.op(op::RAY_QUERY_INTERSECTION_TYPE, t.u32, &[rq, committed]);
                let zero = b.k(0);
                let hit = b.cmp(op::I_NOT_EQUAL, kind, zero);
                let missed = b.cmp(op::I_EQUAL, kind, zero);
                b.m.if_then(hit, |m| {
                    let mut b = B { m, t: &t };
                    let committed = b.k(en::RAY_QUERY_COMMITTED);
                    let dist = b.m.op(op::RAY_QUERY_INTERSECTION_T, t.f32, &[rq, committed]);
                    let inst = b.m.op(op::RAY_QUERY_INTERSECTION_INSTANCE_CUSTOM_INDEX, t.i32, &[rq, committed]);
                    let prim = b.m.op(op::RAY_QUERY_INTERSECTION_PRIMITIVE_INDEX, t.i32, &[rq, committed]);
                    let bary = b.m.op(op::RAY_QUERY_INTERSECTION_BARYCENTRICS, t.v2f, &[rq, committed]);
                    let h = b.load(t.u32, v_h);
                    let tb = b.bits(dist);
                    let h = b.mix(h, tb, k);
                    let ib = b.bits(inst);
                    let ib = b.uk(op::I_MUL, ib, GOLD);
                    let pb = b.bits(prim);
                    let ip = b.u(op::BITWISE_XOR, ib, pb);
                    let h = b.mix(h, ip, k);
                    let bx = b.extract(t.f32, bary, 0);
                    let by = b.extract(t.f32, bary, 1);
                    let bxb = b.bits(bx);
                    let h = b.mix(h, bxb, k);
                    let byb = b.bits(by);
                    let h = b.mix(h, byb, k);
                    b.store(v_h, h);
                    // On from the hit, in a direction from the hash.
                    for i in 0..3 {
                        let step = b.f(op::F_MUL, dv[i], dist);
                        let moved = b.f(op::F_ADD, ov[i], step);
                        b.store(o[i], moved);
                    }
                    let h2 = b.hash32(h);
                    for (i, (src, shift)) in [(h, 0u32), (h, 16), (h2, 0)].into_iter().enumerate() {
                        let s = b.uk(op::SHIFT_RIGHT_LOGICAL, src, shift);
                        let s = b.uk(op::BITWISE_AND, s, 0xFFFF);
                        let f = b.as_float(s);
                        let f = b.fk(op::F_MUL, f, 1.0 / 32_768.0);
                        let f = b.fk(op::F_SUB, f, 1.0);
                        b.store(d[i], f);
                    }
                });
                b.m.if_then(missed, |m| {
                    let mut b = B { m, t: &t };
                    let h = b.load(t.u32, v_h);
                    let salt = b.k(MISS_SALT);
                    let h = b.mix(h, salt, k);
                    b.store(v_h, h);
                    for (&var, &val) in o.iter().zip(&cam_o) {
                        b.store(var, val);
                    }
                    for (i, (cam, shift)) in [(cam_x, 0u32), (cam_y, 8)].into_iter().enumerate() {
                        let s = b.uk(op::SHIFT_RIGHT_LOGICAL, h, shift);
                        let s = b.uk(op::BITWISE_AND, s, 0xFF);
                        let f = b.as_float(s);
                        let f = b.fk(op::F_MUL, f, 0.02 / 256.0);
                        let f = b.fk(op::F_SUB, f, 0.01);
                        let f = b.f(op::F_ADD, cam, f);
                        b.store(d[i], f);
                    }
                    b.store(d[2], one_f);
                });
            },
            |m| {
                let mut b = B { m, t: &t };
                let k = b.load(t.u32, v_k);
                let k1 = b.uk(op::I_ADD, k, 1);
                b.store(v_k, k1);
            },
        );
        let mut b = B { m: b.m, t: &t };
        let h = b.load(t.u32, v_h);
        let h = b.u(op::BITWISE_XOR, h, tag);
        let h = b.flipped(h, flip, p);
        let ptr = b.elem(sb_word, out, p);
        b.store(ptr, h);
    });
    m.finish(t.void, func, t.func, first)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spirv::{MAGIC, VERSION_1_3, check_module, instructions};

    fn entry_of(words: &[u32]) -> Vec<u32> {
        instructions(words).unwrap().into_iter().find(|(o, _)| *o == op::ENTRY_POINT).unwrap().1.to_vec()
    }

    #[test]
    fn every_module_is_well_formed() {
        for (name, words, model, version) in [
            ("vertex", scene_vertex(), en::MODEL_VERTEX, VERSION_1_3),
            ("fragment", scene_fragment(), en::MODEL_FRAGMENT, VERSION_1_3),
            ("compare", compare(), en::MODEL_GL_COMPUTE, VERSION_1_3),
            ("rays", rays(), en::MODEL_GL_COMPUTE, VERSION_1_4),
        ] {
            assert_eq!(check_module(&words), Ok(()), "{name}");
            assert_eq!(&words[..2], &[MAGIC, version], "{name}");
            let e = entry_of(&words);
            assert_eq!(e[0], model, "{name}");
            assert_eq!(e[2], u32::from_le_bytes(*b"main"), "{name}");
        }
    }

    #[test]
    fn the_shaders_have_their_interfaces() {
        let list = |w: &[u32]| instructions(w).unwrap().into_iter().map(|(o, ops)| (o, ops.to_vec())).collect::<Vec<_>>();
        let has = |l: &[(u16, Vec<u32>)], o: u16, ops: &[u32]| l.iter().any(|(x, y)| *x == o && y.ends_with(ops));
        let v = list(&scene_vertex());
        assert!(has(&v, op::DECORATE, &[en::DECO_BUILT_IN, en::BUILT_IN_VERTEX_INDEX]));
        assert!(has(&v, op::DECORATE, &[en::DECO_BUILT_IN, en::BUILT_IN_POSITION]));
        let f = list(&scene_fragment());
        assert!(has(&f, op::EXECUTION_MODE, &[en::MODE_ORIGIN_UPPER_LEFT]));
        assert_eq!(f.iter().filter(|(o, _)| *o == op::IMAGE_SAMPLE_IMPLICIT_LOD).count(), 2, "two filtered samples");
        assert!(has(&f, op::DECORATE, &[en::DECO_FLAT]));
        let c = list(&compare());
        for atomic in [op::ATOMIC_I_ADD, op::ATOMIC_OR, op::ATOMIC_U_MIN] {
            assert_eq!(c.iter().filter(|(o, _)| *o == atomic).count(), 1, "one of each atomic, outside the loop");
        }
        let r = list(&rays());
        assert!(has(&r, op::CAPABILITY, &[en::CAPABILITY_RAY_QUERY]));
        assert!(r.iter().any(|(o, _)| *o == op::EXTENSION));
        assert_eq!(r.iter().filter(|(o, _)| *o == op::RAY_QUERY_INITIALIZE).count(), 1);
        // The ray tracer's interface lists all four globals it uses (SPIR-V 1.4).
        let e = entry_of(&rays());
        assert_eq!(e.len(), 2 + 2 + 4);
    }

    #[test]
    fn they_are_the_same_every_time() {
        assert_eq!(scene_fragment(), scene_fragment());
        assert_eq!(rays(), rays());
    }
}
