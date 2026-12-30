//! Candela's functions: the real ones in a module, a pretended device everywhere else.

use crate::Result;
use crate::error::read;

#[cfg(target_arch = "wasm32")]
mod outside {
    mod raw {
        #[link(wasm_import_module = "candela_1")]
        unsafe extern "C" {
            pub fn send(how: i32, pointer: *const u8, len: usize) -> i32;
            pub fn receive(how: i32, pointer: *mut u8, len: usize, ms: i32) -> i32;
            pub fn wait(ms: i32);
            pub fn describe(pointer: *const u8, len: usize) -> i32;
            pub fn report(pointer: *const u8, len: usize) -> i32;
            pub fn draw(pointer: *const u8, len: usize) -> i32;
            pub fn fail(pointer: *const u8, len: usize);
            pub fn log(pointer: *const u8, len: usize);
            pub fn now() -> i64;
            pub fn firmware(offset: u32, pointer: *mut u8, len: usize) -> i32;
            pub fn progress(percent: i32);
        }
    }

    // Candela reads and writes nothing but the bytes it is given here.
    pub fn send(how: i32, data: &[u8]) -> i32 {
        unsafe { raw::send(how, data.as_ptr(), data.len()) }
    }
    pub fn receive(how: i32, buffer: &mut [u8], ms: i32) -> i32 {
        unsafe { raw::receive(how, buffer.as_mut_ptr(), buffer.len(), ms) }
    }
    pub fn wait(ms: i32) {
        unsafe { raw::wait(ms) }
    }
    pub fn describe(json: &str) {
        unsafe { raw::describe(json.as_ptr(), json.len()) };
    }
    pub fn report(json: &str) {
        unsafe { raw::report(json.as_ptr(), json.len()) };
    }
    pub fn draw(json: &str) {
        unsafe { raw::draw(json.as_ptr(), json.len()) };
    }
    pub fn fail(text: &str) {
        unsafe { raw::fail(text.as_ptr(), text.len()) }
    }
    pub fn log(text: &str) {
        unsafe { raw::log(text.as_ptr(), text.len()) }
    }
    pub fn now() -> i64 {
        unsafe { raw::now() }
    }
    pub fn firmware(offset: u32, buffer: &mut [u8]) -> i32 {
        unsafe { raw::firmware(offset, buffer.as_mut_ptr(), buffer.len()) }
    }
    pub fn progress(percent: i32) {
        unsafe { raw::progress(percent) }
    }
}

#[cfg(not(target_arch = "wasm32"))]
use crate::testing::outside;

pub fn send(how: i32, data: &[u8]) -> Result {
    read(outside::send(how, data)).map(|_| ())
}

pub fn receive(how: i32, buffer: &mut [u8], ms: u32) -> Result<usize> {
    read(outside::receive(how, buffer, ms.min(60_000) as i32))
}

pub fn wait(ms: u32) {
    outside::wait(ms.min(60_000) as i32);
}

pub fn now() -> u64 {
    outside::now() as u64
}

pub fn firmware(offset: usize, buffer: &mut [u8]) -> Result<usize> {
    read(outside::firmware(offset as u32, buffer))
}

pub use outside::{describe, draw, fail, log, progress, report};
