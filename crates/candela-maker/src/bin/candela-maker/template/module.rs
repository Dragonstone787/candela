//! What Candela runs for the @product@. The protocol here is made up: put your device's in
//! its place, and list each message in maker.json.

use candela_sdk::*;

const LEDS: usize = 30;
const LEDS_PER_REPORT: usize = 20;

#[derive(Debug, Default)]
struct Product;

/// Sends `data` in a report of 65 bytes; the first one is the report id, 0 for none.
fn send(data: &[u8]) -> Result {
    let mut report = [0u8; 65];
    report[1..=data.len()].copy_from_slice(data);
    hid::output(&report)
}

impl Device for Product {
    fn open(&mut self, _: &Opened) -> Result<Description> {
        send(&[0x80])?;
        let mut answer = [0u8; 64];
        hid::input(&mut answer, 500).say("The device didn't answer")?;
        let firmware = format!("{}.{}.{}", answer[1], answer[2], answer[3]);
        Ok(Description::new().firmware(&firmware).fps(60.0).zone(Zone::row("Strip", LEDS)))
    }

    fn frame(&mut self, colours: &[Rgb]) -> Result {
        for (i, part) in colours.chunks(LEDS_PER_REPORT).enumerate() {
            let mut data = [0u8; 63];
            data[..3].copy_from_slice(&[0xA0, (i * LEDS_PER_REPORT) as u8, part.len() as u8]);
            for (to, c) in data[3..].chunks_exact_mut(3).zip(part) {
                to.copy_from_slice(&[c.r, c.g, c.b]);
            }
            send(&data).say("The device didn't take the colours")?;
        }
        Ok(())
    }
}

candela_sdk::device!(Product);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_go_out_in_two_reports() {
        testing::answer(&[0, 0x80], &[0x80, 1, 0, 0]);
        let mut product = Product;
        product.open(&Opened::product("@id@")).unwrap();
        testing::sent();
        product.frame(&[Rgb::new(1, 2, 3); LEDS]).unwrap();
        let sent = testing::sent();
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[1][..7], [0, 0xA0, 20, 10, 1, 2, 3]);
    }
}
