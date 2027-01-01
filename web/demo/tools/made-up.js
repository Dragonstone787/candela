// @ts-check
// The demo's answers no recording gives, as they would hold what is on a real PC: a
// problem report with everything in it made up, and the list of versions with the
// demo's own only (it asks no other server). plan.js takes them.

/** `GET /api/report`. What stands in square brackets is what a real one leaves out. */
export const REPORT = {
  name: 'candela-report-demo.txt',
  head: 'Candela problem report (made up for the demo)\nWords in square brackets stand for what was left out; the same number is the same thing.\n',
  sections: [
    {
      id: 'versions',
      title: 'Versions',
      text: [
        '== Versions ==',
        'Candela (the demo)',
        'System: Windows 11 Pro 24H2 (kernel 26100), x86_64',
        'Administrator rights: yes',
        'Running for: 42 min',
        'Computer: [computer 1], signed in as [user 1]',
        '',
      ].join('\n'),
    },
    {
      id: 'modules',
      title: 'Modules',
      text: [
        '== Modules ==',
        'Installed: Lian Li, Corsair, ASUS motherboards, RGB memory sticks',
        'Experimental drivers: off',
        '',
      ].join('\n'),
    },
    {
      id: 'devices',
      title: 'Devices',
      text: [
        '== Devices ==',
        'Lian Li UNI HUB SL-INF (lianli_uni_hub_sl_inf), serial [serial 1]: running, 60 frames a second',
        'Corsair LS100 Smart Lighting Kit (corsair_ls100), serial [serial 2]: running',
        'Philips Hue lamp at [address 1]: running',
        'A mouse whose name its owner gave it, [name 1]: off',
        '',
      ].join('\n'),
    },
    {
      id: 'settings',
      title: 'Settings',
      text: [
        '== Settings ==',
        'Profile: Default, 3 profiles',
        'Settings folder: [settings folder]',
        'Hotkeys: 2',
        'Webhook: [secret 1]',
        '',
      ].join('\n'),
    },
    {
      id: 'log',
      title: 'Log',
      text: [
        '== Log ==',
        '12:00:01 Candela started from [program folder]',
        '12:00:02 Found 9 devices',
        '12:00:03 [computer 1] answers at [address 2]',
        '',
      ].join('\n'),
    },
  ],
};

/** `GET /api/update/versions`. @param {string} current */
export const versions = (current) => ({
  current,
  versions: [{ version: current, name: 'Candela', url: null, published_at: null, prerelease: false, older: false, size: null, problems: [], settings_from: null }],
});
