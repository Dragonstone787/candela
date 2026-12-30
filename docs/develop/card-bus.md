# The card bus process

On Windows, Candela uses NVIDIA's functions `NvAPI_I2CReadEx` and `NvAPI_I2CWriteEx` for the lighting on graphics cards.
They have a leak: each call opens a graphics handle for every adapter in the PC and closes only the one for the card.
You only get the others back when the process ends. A process can have 2^24 of them, and after that NVAPI, DXGI and
Direct3D stop working in it. Then the lighting on the card is gone, and so are the list of monitors and the screen
ambience.

That's why the service never calls these functions itself. It starts a second process, `candela --card-bus`, when it
first opens an NVIDIA card's I²C port, either for the card's lighting or for a Power Detector+. Without such a card, the
process never starts. The code is in `crates/candela-smbus/src/card_bus/`.

The two processes talk through stdin and stdout, with one line of JSON for each request and each answer (`protocol.rs`).
A request is a whole sequence for one card (`SharedBus::execute_all`). The service keeps the port's lock and
`Global\Access_NV_I2C` around the request, and it also checks what may go to which address.

After 50,000 calls, a new process takes over between two sequences (`client.rs`). The old one keeps working until the
new one is ready, so nothing has to wait.

If the process hangs or dies, the caller gets an error within 4 seconds, which is before the bus's own limit of 5, and a
new process is started. A sequence is never sent twice. Candela also waits until Windows says that the old process is
gone, because a call that hangs in the driver could still go through, and its bytes would then end up behind the
register address of the next sequence. If the process keeps failing, the pause before the next start grows to up to a
minute.

The process ends when no card's port is open any more, and when the service stops, after the lighting was given back. It
also ends when its stdin is closed, even if a call is hanging, and it's in a job that Windows ends together with the
service. When the PC shuts down, the process is closed after the service, like the emergency service. No new one starts
while the session ends or while Setup replaces files. Setup doesn't have to do anything special, because it ends the
process with everything else in the folder.

Short commands such as `candela probe astral` call NVAPI directly.

So that the next leak like this one gets noticed, the service counts its graphics handles once a minute
(`graphics_handles.rs`). At a quarter of the limit it writes a warning to the log, and the problem report contains the
number.

`card_bus/measuring.rs` measures all of this on a real PC. With an RTX 3090 and three adapters, each call leaks 2
handles, and with the extra process the service leaks none. A call takes 0.07 ms longer that way, and a sequence of 40
takes 0.3 ms longer. Starting the process takes 20 ms, and it needs 16 MB of memory.
