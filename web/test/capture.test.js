import { test } from 'node:test';
import assert from 'node:assert/strict';
import {
  devicesText, droppedText, etwText, exportName, exportUrl, fmtBytes, fmtDuration, noneWithData, platformName, sniffCapture,
  sourceText,
} from '../js/lib/capture.js';

test('durations, sizes and sources in words', () => {
  assert.equal(fmtDuration(61_234_000), '1 min 1 s');
  assert.equal(fmtDuration(4_000_000), '4 s');
  assert.equal(fmtDuration(3_725_000_000), '1 h 2 min');
  assert.equal(fmtDuration(undefined), '0 s');
  assert.equal(fmtBytes(830), '830 bytes');
  assert.equal(fmtBytes(48_211), '48 KB');
  assert.equal(fmtBytes(1_234_567), '1.2 MB');
  assert.equal(fmtBytes(33_000_000), '33 MB');
  assert.equal(sourceText('etw'), 'Windows’ USB tracing');
  assert.equal(sourceText('usbpcap'), 'USBPcap');
  assert.equal(sourceText('import'), 'Imported');
  assert.equal(platformName('windows'), 'Windows');
  assert.equal(platformName('freebsd'), 'freebsd');
});

test('what was left out, and which devices', () => {
  assert.equal(droppedText({ other_devices: 4120, input_reports: 0, unknown_input: 0, media: 3, over_limit: 0 }), '4,120 from other devices and 3 audio, video and storage data');
  assert.equal(droppedText({ other_devices: 0 }), '');
  assert.equal(droppedText(null), '');
  assert.equal(devicesText([{ name: 'UNI HUB SL-INF', vendor: 'Lian Li', vid: '0cf2', pid: 'a102' }]), 'UNI HUB SL-INF (Lian Li)');
  assert.equal(devicesText([{ name: 'Lian Li UNI HUB', vendor: 'Lian Li' }, { name: null, vid: '1b1c', pid: '0c10' }]), 'Lian Li UNI HUB and 1b1c:0c10');
  assert.equal(devicesText([]), 'No device');
});

test('exports: addresses and file names', () => {
  assert.equal(exportUrl('20261210-153012-4f2a', 'json'), '/api/capture/sessions/20261210-153012-4f2a/export?format=json');
  assert.equal(exportUrl('a b', 'replay', 2), '/api/capture/sessions/a%20b/export?format=replay&device=2');
  assert.equal(exportName('x', 'json'), 'x.candela-capture.json');
  assert.equal(exportName('x', 'pcapng'), 'x.pcapng');
  assert.equal(exportName('x', 'replay', 1), 'x-device1.jsonl');
});

test('files the import takes, by their first bytes', () => {
  assert.equal(sniffCapture(Uint8Array.from([0x0a, 0x0d, 0x0d, 0x0a, 0, 0])), 'pcapng');
  assert.equal(sniffCapture(Uint8Array.from([0xd4, 0xc3, 0xb2, 0xa1])), 'pcap');
  assert.equal(sniffCapture(Uint8Array.from([0xa1, 0xb2, 0x3c, 0x4d])), 'pcap', 'nanosecond pcap');
  assert.equal(sniffCapture(new TextEncoder().encode('\n  {"format": 1}')), 'json');
  assert.equal(sniffCapture(new TextEncoder().encode('hello')), null);
  assert.equal(sniffCapture(new Uint8Array(0)), null);
});

test('how Windows’ USB tracing went', () => {
  const ucx = 'Microsoft-Windows-USB-UCX';
  const etw = {
    providers: [
      { name: ucx, keywords: '0x8181', keyword_names: ['Default', 'PartialDataBusTrace', 'FullDataBusTrace', 'Rundown'] },
      { name: 'Microsoft-Windows-USB-USBHUB3', keywords: '0x8001' },
    ],
    events: [
      { provider: ucx, id: 27, version: 0, what: 'bulk/interrupt transfer done', count: 263_738, other_devices: 262_140, with_data: 0 },
      { provider: ucx, id: 21, version: 0, what: 'control transfer done', count: 1000, with_data: 0 },
      { provider: ucx, id: 21, version: 1, what: 'control transfer done', count: 3 },
      { provider: ucx, id: 29, what: 'bulk/interrupt transfer done, with data', count: 500, other_devices: 500 },
      { provider: ucx, id: 22, what: 'control transfer done, with data', count: 2, data_unread: 2 },
      { provider: ucx, id: 5, what: 'device (rundown)', count: 9 },
    ],
    with_data: 0,
    without_data: 2601,
  };
  assert.deepEqual(etwText(etw), {
    keywords: '0x8181',
    names: 'Default, PartialDataBusTrace, FullDataBusTrace, Rundown',
    data: '0 of 2,601 transfers that moved data came with it',
    events: [
      '21 control transfer done: 1,003, none with data',
      '22 control transfer done, with data: 2, none with data, 2 not readable',
      '27 bulk/interrupt transfer done: 1,598, none with data',
    ],
  });
  assert.equal(noneWithData(etw), true);
  assert.equal(noneWithData({ ...etw, with_data: 4 }), false);
  assert.equal(noneWithData(undefined), true, 'older captures: the page warns only when none came');
  assert.equal(etwText(null), null);
  assert.deepEqual(etwText({}), { keywords: 'unknown', names: '', data: 'No transfer moved data', events: [] });
});
