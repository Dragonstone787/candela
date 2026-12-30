# Replay traces

A trace is a recorded conversation with a HID device. It has one JSON object per line, in the order things happened:

```text
{"dir":"in","data":"0300"}
{"dir":"out","data":"0001"}
{"dir":"in","data":"01000c"}
{"dir":"feature_out","data":"0702ff"}
{"dir":"feature_in","data":"0702ff00"}
```

| `dir`         | What it is                                                        |
|---------------|-------------------------------------------------------------------|
| `out`         | an output report the host wrote (`HidIo::write`)                  |
| `in`          | an input report the host read (`read_timeout`, `get_input_report`)|
| `feature_out` | a feature report the host sent (`send_feature_report`)            |
| `feature_in`  | a feature report the host read (`get_feature_report`)             |

`data` is hex, with the bytes as hidapi passes them. `out`, `feature_out` and `feature_in` start with the report id,
which is `00` for a device without numbered reports. `in` is the report as a read returns it, so it only has an id if
the device numbers its reports. A read that timed out leaves no line.

`hid_util::ReplayIo` plays a trace back. The code under test has to send exactly the recorded `out` and `feature_out`
reports, in the same order, and its reads get the recorded `in` and `feature_in` reports. Those recorded before the
first report from the host are there from the start. Each of the others arrives once the host report before it has been
sent. When nothing is waiting, a read times out. `finish()` names the first difference, or the recorded reports that
were never sent. The screen drivers replay the same files on their test bus (`candela_lcd::transport::replay`).

## Where the traces are

- `crates/candela-lcd/tests/traces/` has traces of two screen drivers, recorded from their scripted mocks
  (`crates/candela-lcd/tests/replay.rs`). If you change the protocol on purpose, record them again with
  `CANDELA_BLESS_TRACES=1 cargo test -p candela-lcd --test replay` and look through the diff.
- `traces/example.jsonl` in this folder is written by hand, for the tests of the replay code itself (`replay.rs`).
- `traces/msi_laptop_keyboard-*.jsonl` has the reports that msi-perkeyrgb's own code makes for two settings. They
  weren't recorded on hardware. The unit tests of the MSI laptop keyboard driver replay them
  (`src/msi_laptop_keyboard/tests.rs`).

## Record a trace on real hardware

A trace from real hardware is worth more than one from a mock, because it has the device's real answers.

1. Pick one short scenario and write it down the way the test will run it, for example "start, set every LED to red, set
   fan 1 to 50 %, stop". A trace only replays if the code does the same steps in the same order.
2. Record it with Candela's **Device capture** module and export the session as **Replay trace**. To record what
   Candela's own driver sends and reads, untick **Hand it back first, so only the maker's app drives it**. You can also
   record the maker's app doing the same steps, or import a USB capture of it (USBPcap and Wireshark on Windows, usbmon
   on Linux).

   If you convert a USB capture by hand, interrupt OUT transfers and SET_REPORT requests of type Output are `out`,
   interrupt IN transfers are `in`, SET_REPORT of type Feature is `feature_out`, and the data stage of GET_REPORT of
   type Feature is `feature_in`. A device without numbered reports sends no report id over USB, so add the `00` that
   hidapi puts first for `out`, `feature_out` and `feature_in`.
3. Check the trace before you commit it.
   - It may only contain normal operation. Never record firmware updates, bootloader commands or anything that saves
     settings to the device's flash.
   - Look for serial numbers, names and other personal data in the reports, and replace them in the trace and in the
     test.
   - Save it in the form that `hid_util::trace_lines` writes (lowercase hex, `dir` before `data`) and name it
     `<driver>-<scenario>.jsonl`. The test `every_trace_file_is_well_formed` checks this.
4. Write the test next to the trace. For a lighting driver, build it over `ReplayIo::new(parse_trace(..))`. For a screen
   driver, attach the trace to a `MockBus` with `Replay::attach`. Run the scenario and assert that `finish()` is `Ok`.

The lighting drivers in this crate still make their devices only from an opened hidapi interface. To replay one, it
needs a constructor that takes any `HidIo`, as the screen drivers have, for example
`#[doc(hidden)] pub fn with_io(io, entry)`.
