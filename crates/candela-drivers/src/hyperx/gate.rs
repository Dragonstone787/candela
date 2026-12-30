//! The allow-list every report passes right before it is written (section 11):
//! the device's ids must be those of the product the port was opened for (never
//! a microphone's audio device, never a product the driver doesn't open), and
//! the report must be one of that product's variant's messages, in its shape.

use super::models::{self, AUDIO, Product, Variant};
use super::{Report, variant_c, variant_d, variant_f, variant_p, variant_r};

/// The allow-list of one open device.
#[derive(Debug)]
pub(super) struct Gate {
    vid: u16,
    pid: u16,
    product: &'static Product,
    /// Variant R: the report lengths the collection declares.
    lengths: variant_r::Lengths,
    /// Variant F: the colour message expected next (`None`: a start message).
    next: Option<u8>,
}

impl Gate {
    pub fn new(vid: u16, pid: u16, product: &'static Product, lengths: variant_r::Lengths) -> Self {
        Self {
            vid,
            pid,
            product,
            lengths,
            next: None,
        }
    }

    /// Whether `r` may go out now; `Err` says why not. A report that may goes
    /// into the variant F sequence.
    pub fn check(&mut self, r: &Report) -> Result<(), String> {
        let (vid, pid) = (self.vid, self.pid);
        if AUDIO.contains(&(vid, pid)) {
            return Err(format!(
                "{vid:04x}:{pid:04x} is a microphone's audio device, which Candela only reads"
            ));
        }
        let id = models::admit(vid, pid)?;
        if id.product.name != self.product.name {
            return Err(format!(
                "{vid:04x}:{pid:04x} is a {}, not a {}",
                id.product.name, self.product.name
            ));
        }
        let p = self.product;
        match p.variant {
            Variant::F(s) => {
                self.next = variant_f::check(&s, p.brightness_only, self.next, r)?;
                Ok(())
            }
            Variant::R(a) => variant_r::check(&a, &self.lengths, r),
            Variant::P(planes) => variant_p::check(&planes, r),
            Variant::D(z) => variant_d::check(&z, r),
            Variant::C => variant_c::check(r),
        }
    }

    /// After a write failed: the next variant F frame starts afresh.
    pub fn reset(&mut self) {
        self.next = None;
    }
}
