<!-- What does this change, and why? Link the issue if there is one. -->

Tested on real hardware: <!-- which devices, or "no, only in tests" -->

- [ ] `scripts/test-all.sh` passes, and `npm --prefix web run check` if the web interface changed
- [ ] Code for Windows passes Clippy for `x86_64-pc-windows-gnu`
- [ ] There are tests for the change (drivers: with `MockIo`, or with traces and captures if there are any)
- [ ] Drivers follow the [safety rules](https://github.com/Dragonstone787/candela/blob/main/docs/develop/devices/safety-rules.md), and only something the user wants to save goes into a device's flash or EEPROM
- [ ] No code from GPL projects, and ported MIT, Apache or BSD code is listed in THIRD-PARTY-NOTICES.md
- [ ] Nothing runs or polls while its feature is off, and there are no helper processes
- [ ] Old settings files still load
- [ ] The docs are up to date: `docs/guide/` for what users see, `docs/develop/api/` for HTTP routes
