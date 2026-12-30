# Linux device permissions

USB lighting controllers show up on Linux as `/dev/hidraw*` or as raw USB devices, and only root may open them. A udev
rule changes that. It is a line in a text file that tells Linux who may open which device. With the rules below, Candela
can run as your own user.

Save this as `/etc/udev/rules.d/60-candela.rules`:

```udev
# Corsair (Lighting Node, LS100, LT100, Commander Pro, COMMANDER DUO, Hydro coolers, HXi and RMi power supplies, keyboards, mice, the Void, HS70, Virtuoso and HS80 headsets and their receivers, the LCD screens of pump covers, pump caps and the XC7 block, ...)
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="1b1c", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Corsair's older Asetek coolers (Hydro H80i GT, H100i GTX, H110i GTX, H80i v2,
# H100i v2, H115i, H80i PRO, H100i PRO, H115i PRO, H150i PRO): raw USB, these ids only
SUBSYSTEM=="usb", ATTRS{idVendor}=="1b1c", ATTRS{idProduct}=="0c02|0c03|0c07|0c08|0c09|0c0a|0c12|0c13|0c15|0c16", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# ASUS (Aura motherboard controller, ROG and TUF mice, keyboards and receivers, laptop keyboards, motherboard LCD, ROG monitors' lights)
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="0b05", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# ASUS ROG motherboard LCD (X870E Extreme, X870E Glacial): raw USB for flash uploads,
# and the Extreme's panel in update mode (1c82) for its firmware update
SUBSYSTEM=="usb", ATTRS{idVendor}=="0b05", ATTRS{idProduct}=="1c83", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
SUBSYSTEM=="usb", ATTRS{idVendor}=="0b05", ATTRS{idProduct}=="1c82", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
SUBSYSTEM=="usb", ATTRS{idVendor}=="0b05", ATTRS{idProduct}=="1d93", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# ASUS ROG Ryujin II and Ryujin III Extreme: raw USB for the screen's pictures
SUBSYSTEM=="usb", ATTRS{idVendor}=="0b05", ATTRS{idProduct}=="1988|1bcb", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Gigabyte RGB Fusion 2.0 motherboard controllers (IT8297, IT5702, IT5711, IT82950):
# these four ids only, as ITE's vendor id is shared with other makers' devices
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="048d", ATTRS{idProduct}=="8297|5702|5711|8950", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Gigabyte GC-USB RGB module
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="0414", ATTRS{idProduct}=="a100", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# ASRock Polychrome motherboard LED controller, DeskMini X300 LED controller
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="26ce", ATTRS{idProduct}=="01a2", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="26ce", ATTRS{idProduct}=="01a6", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Lian Li UNI hubs and the wired Strimer Plus (ENE)
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="0cf2", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Lian Li AIOs, the UNI FAN TL controller and wireless dongles (Nuvoton and WCH chips;
# every L-Wireless device goes through the dongles);
# on Nuvoton's id too, Thermalright's digital displays (8001) and Frozen Magic screens (5302)
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="0416", ATTRS{idProduct}=="73[0-9a-f][0-9a-f]|8001|5302", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
SUBSYSTEM=="usb", ATTRS{idVendor}=="0416", ATTRS{idProduct}=="80[0-9a-f][0-9a-f]", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
SUBSYSTEM=="usb", ATTRS{idVendor}=="0416", ATTRS{idProduct}=="5406|5408", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
SUBSYSTEM=="usb", ATTRS{idVendor}=="87ad", ATTRS{idProduct}=="70db", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
SUBSYSTEM=="usb", ATTRS{idVendor}=="1a86", ATTRS{idProduct}=="e30[45]", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="1a86", ATTRS{idProduct}=="2107", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Lian Li FLEX and P28 V2 fans on their own USB cable (these ids only)
SUBSYSTEM=="usb", ATTRS{idVendor}=="43a8", ATTRS{idProduct}=="010[1-7]", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Lian Li screens on raw USB (HydroShift II, Lancool 207 Digital, Universal Screen,
# Vision, Flex LCDs, wireless LCD fans) and the HydroShift II's pump and fans
SUBSYSTEM=="usb", ATTRS{idVendor}=="1cbe", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Thermalright Frozen Magic 360 Scenic screen (ALi chip; this id only)
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="0418", ATTRS{idProduct}=="5304", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Thermalright cooler screens that are a USB disk: the disk's SCSI node, which is raw
# access to it, so exactly this id, never a pattern or a whole vendor
SUBSYSTEM=="scsi_generic", ATTRS{idVendor}=="0402", ATTRS{idProduct}=="3922", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Lian Li Edge Hub Advanced (this id only)
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="39b0", ATTRS{idProduct}=="0101", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Lian Li UNI FAN TL LCD screens
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="04fc", ATTRS{idProduct}=="7393", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# ARCTIC Fan Controller (this id only; the RGB Controller's serial chip, 1a86:7523, is never opened)
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="3904", ATTRS{idProduct}=="f001", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Keychron keyboards, and those of Lemokey, its gaming brand
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="3434", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="362d", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Razer keyboards, keypads, mice, mousemats, stands, docks and the Chroma ARGB controller,
# Blade laptops' keyboards, Kraken headsets, speakers and Chroma accessories, and the PWM PC Fan Controller
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="1532", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Logitech G mice, keyboards, headsets, speakers and their receivers, and the G29,
# G27 and G923 wheels' rev lights (also the
# newer headsets: PRO X 2 LIGHTSPEED, G522, G325, PRO X3 and ASTRO A20 X, and the
# ASTRO A50 (5th generation) and A50 X base stations, 0b1c and 0b0b)
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="046d", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# SteelSeries mice, keyboards and Arctis headsets with their dongles, base stations and GameHubs, whose audio settings Candela changes, the screens of the Arctis Nova Pro base stations, and the per-key keyboards of MSI laptops, 1122 (not the SRW-S1 wheel, 1410, or MSI's laptop light bar controller, 1161, which Candela never opens; nor does it open a headset, dongle or base updating its firmware, though this rule reaches those ids too)
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="1038", ATTRS{idProduct}=="12[0-9a-f][0-9a-f]|13[0-9a-f][0-9a-f]|16[0-9a-f][0-9a-f]|17[0-9a-f][0-9a-f]|18[0-9a-f][0-9a-f]|22[0-9a-f][0-9a-f]|230a|2317|1122", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Alienware and Dell G laptops' and desktops' lighting controllers (these ids only:
# Alienware's monitors under the same vendor id must never be written to)
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="187c", ATTRS{idProduct}=="0526|0527|0528|0529|0530|0550|0551", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Lenovo Legion, LOQ and IdeaPad Gaming laptops' keyboards (these ids only: ITE's
# vendor id is shared with other makers' devices)
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="048d", ATTRS{idProduct}=="c955|c956|c957|c963|c965|c967|c968|c973|c975|c977|c978|c983|c984|c985|c987|c988|c993|c994|c995|c997|c998|c197", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Acer Nitro and Predator laptops' keyboards (ENE KB5130, this id only): on I²C, with
# no USB parent, so the rule matches the HID device's name, bus 0018
KERNEL=="hidraw*", KERNELS=="0018:0CF2:5130.*", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# HP Omen 30L desktop lighting (this id only: HP's vendor id is shared with
# printers and docks)
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="103c", ATTRS{idProduct}=="84fd", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Clevo and Tuxedo laptops' per-key keyboards (ITE 8291, 829x) and light bar (these
# ids only: ITE's vendor id is shared with other makers' devices)
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="048d", ATTRS{idProduct}=="600b|8910|7001", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Gigabyte AORUS 17X, 15 BKF and 16X laptops' keyboards (these ids only: never the
# backlights next to them, 7a42, 7a44 and 8012)
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="0414", ATTRS{idProduct}=="7a3f|7a43|8005", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# HyperX keyboards, mice, mousepads and microphones (these ids only: Kingston's and
# HP's vendor ids are shared with storage, printers and docks), and the QuadCast 2
# and 2 S audio devices (07b4, 0d84), whose mute report Candela reads, never writes
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="0951", ATTRS{idProduct}=="171f|16be|16dc|1711|16e5|1734|16e6|16d3|16d7|16de|16e4|16e2|16e1|1727|1705|1741", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="03f0", ATTRS{idProduct}=="0f8b|068c|0294|028c|048c|0d8b|098c|09af|02b5|058f|0591|0c8e|038f|098f|0cc2|02a1|0490|0d8f|088e|068e|0f8f|048e|028e|0b97|0d97|0f98|0da0|0ba0|0ab5|0f8d|07b4|0d84|0ac2|08c5|08c2|0fa0|0bb8|0ab8|0abd|0cbd|0ebe|04bf|06bf|0f97|0299|01c8|0bc0|0ac1|0cc1", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# HyperX QuadCast S, DuoCast and QuadCast 2 lighting: when interface 0 has no
# hidraw node, its reports go out as USB control transfers on that interface
SUBSYSTEM=="usb", ATTRS{idVendor}=="0951", ATTRS{idProduct}=="171f", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
SUBSYSTEM=="usb", ATTRS{idVendor}=="03f0", ATTRS{idProduct}=="0f8b|068c|0294|028c|048c|0d8b|098c|09af", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# ASTRO A50 (Gen 4) base station in PC mode (002c), and in console mode (002b), where Candela only recognises it
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="9886", ATTRS{idProduct}=="002c|002b", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Wooting keyboards: old firmware under Atmel's vendor id (only these two; 2402
# and 2403 are update mode), and the current firmware's ids
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="03eb", ATTRS{idProduct}=="ff01|ff02", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="31e3", ATTRS{idProduct}=="110[0-2]|120[0-2]|121[0-2]|122[0-2]|123[0-2]|130[0-2]|131[0-2]|132[0-2]|134[0-2]|140[0-2]|141[0-2]|151[0-2]", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# ROCCAT and Turtle Beach keyboards, ROCCAT's mice and the KP7 keypad (these ids only:
# ROCCAT's other mice and the other ids under these vendors are never opened)
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="1e7d", ATTRS{idProduct}=="3124|69a0|314c|30f7|311a|3167|2f4e|2ee2|2f09|307a|3098|2fee|6978|3aa9|2c92|2c8e|2e27|2e2c|2c88|2de6|2de1|2e22", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="10f5", ATTRS{idProduct}=="5024|501b|501c|5001|503a", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Ducky One 2 RGB and Shine 7, One 2 RGB TKL and One Series RGB (these ids only:
# Holtek's vendor id is many makers', and 1348, 1356 and 1245 are update mode)
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="04d9", ATTRS{idProduct}=="0348|0356|0245", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Das Keyboard 4Q, 5Q and 5QS
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="24f0", ATTRS{idProduct}=="2037|2020|209a", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Gigabyte AORUS M2 mouse (this id only: not the ATC800 cooler or the C300 Glass case)
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="1044", ATTRS{idProduct}=="7a40", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# MSI motherboards: the Mystic Light controller (MS-7Bxx to MS-7Exx and a few
# others as 1462:<model number>, newer boards and the 800 series as 0db0:0076)
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="1462", ATTRS{idProduct}=="7[b-e][0-9a-f][0-9a-f]|1720|3ea4|4459|905d|b926", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="0db0", ATTRS{idProduct}=="0076", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Gigabyte AORUS WATERFORCE X coolers (only read, and only without the kernel's driver)
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="1044", ATTRS{idProduct}=="7a4d", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# MSI Coreliquid coolers (the K360's id is its screen's too, which Candela leaves alone)
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="0db0", ATTRS{idProduct}=="6a05|6a04|6a11|6a10|6a15|edfc|3474|6a16|b130", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# MSI Coreliquid S360, S280, X360 and X240 screens (not the D360's and D240's). Candela
# opens one only once you turn it on.
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="0db0", ATTRS{idProduct}=="9ba6|75b6|5259|c7b2", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="1462", ATTRS{idProduct}=="9ba6", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# MSI MEG Ai and MPG Ai TS power supplies (only read)
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="0db0", ATTRS{idProduct}=="e749|56d4|c9eb|aa6f|808c", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# NZXT E500, E650 and E850 power supplies (only read; their vendor id is 7793, not
# NZXT's 1e71)
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="7793", ATTRS{idProduct}=="5911|5912|2500", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# NZXT Kraken coolers and their screens, Smart Device, Grid+ and HUE 2
# controllers, Control Hub, N7 motherboards' lighting (these ids only, never the
# Krakens' bootloaders, 3011 and 3015); raw USB for the frames of the Krakens' screens
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="1e71", ATTRS{idProduct}=="170e|1715|2007|2014|3008|300e|300c|3012|3014|1714|1711|2001|2002|2006|200d|200f|2009|200e|2010|2011|2019|201f|2020|2012|2021|2005|200b|201b|2015|2022", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
SUBSYSTEM=="usb", ATTRS{idVendor}=="1e71", ATTRS{idProduct}=="3008|300e|300c|3012|3014", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Thermaltake Riing, Riing Plus, Riing Trio and Riing Quad controllers, the LED fan
# box, the iRGB Plus power supply and the screens of the Tower 500, 233d, of the RC Pro,
# 232a, and of the Toughliquid Ultra and Floe RC Ultra, 2328 (these ids only: never
# the other screens)
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="264a", ATTRS{idProduct}=="1f4[1-9a-f]|1f5[01]|1fa[5-9a-f]|1fb[0-5]|213[5-9a-f]|214[0-5]|226[0-9a-f]|2270|232b|2329|233d|232a|2328", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Fractal Design Adjust Pro Hub and Radius
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="36bc", ATTRS{idProduct}=="1002|1003", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# be quiet! IO Controller and Controller Pro, Dark Power Pro 14 IO and Dark Perk mice
# (these ids only: never the family's firmware loaders)
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="373f", ATTRS{idProduct}=="0010|0012|0023|0024|0025|0026|0003|0005|0007", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Aqua Computer devices, for kernels whose own driver doesn't know them
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="0c70", ATTRS{idProduct}=="f00e|f011|f00d|f00a|f010|f012|f014|f015|f00b|f001|f003|f0b6|f0bd", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Cooler Master ARGB controllers, MM712 mouse, MasterKeys Pro, MK750, SK630 and SK650 keyboards,
# MP750 mats, AMD Wraith Prism
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="2516", ATTRS{idProduct}=="1011|1000|0173|01c9|01cb|0169|003c|003b|0047|0067|0089|008d|0105|0107|0109|0051", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Sharkoon SKILLER SGK50 S2, S3 and S4 (VIA)
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="6332", ATTRS{idProduct}=="3662|3663|1020", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Sony DualShock 4 (both versions, the USB wireless adapter, the STRIKEPAD grip),
# DualSense and DualSense Edge: on a cable, then over Bluetooth (no USB parent there,
# so the rule matches the HID device's name, bus 0005)
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="054c", ATTRS{idProduct}=="05c4|05c5|09cc|0ba0|0ce6|0df2", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
KERNEL=="hidraw*", KERNELS=="0005:054C:05C4.*|0005:054C:09CC.*|0005:054C:0CE6.*|0005:054C:0DF2.*", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# HyperX Cloud wireless headsets' dongles (these ids only: Kingston's and HP's
# vendor ids are on many other devices)
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="0951", ATTRS{idProduct}=="1718|0b92|16ea|16eb|1749|16c4|1723", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="03f0", ATTRS{idProduct}=="018b|0696|0d93|069f|0995|05b7|0c9d|06be|02cc|1743|1765|098d|0e90", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# HyperX Cloud Alpha 2 Wireless (its base station's controller, 08be), Cloud Alpha S
# (16ed), wired Cloud III (089d, 03cc, 0ace), Cloud Core Wireless and Cloud Stinger
# Core Wireless dongles (173f, 170b): these ids only
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="0951", ATTRS{idProduct}=="16ed|173f|170b", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="03f0", ATTRS{idProduct}=="08be|089d|03cc|0ace", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Jabra Link 380 and 390 dongles, and the Evolve2 65 Flex and Evolve3 75 on their cable
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="0b0e", ATTRS{idProduct}=="24c7|24c8|24c9|24ca|2e50|2e51|2e56|2e57|2517|2518|2519|2546|2547|2548", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Poly BT700 and Plantronics BT600 dongles
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="047f", ATTRS{idProduct}=="02e6|02ee", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# DeepCool digital status displays on coolers and cases (these ids only: not the
# MYSTIQUE's screen or the SPARTACUS controller, which Candela never opens)
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="3633", ATTRS{idProduct}=="0001|0002|0003|0004|0005|0006|0007|0008|000a|000c|000d|000f|0010|0011|0012|0013|0015|0016|001b|001f|0029|002a|002b|002c|003b|003f", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# DeepCool picture screens (LM240 and LM360, SPARTACUS, LT360 VISION), raw USB
SUBSYSTEM=="usb", ATTRS{idVendor}=="3633", ATTRS{idProduct}=="0026|0027|002e", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# DeepCool CH510 Mesh Digital: a chip maker's id, so only with the CH510's product string
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="34d3", ATTRS{idProduct}=="1100", ATTRS{product}=="FMD FT072 IAP", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# ID-COOLING FX240 LCD and FX360 LCD screen: not a registered id, so only with the
# screen's product string
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="2000", ATTRS{idProduct}=="3000", ATTRS{product}=="*HOTSPOTEKUSB HID DEMO", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Valkyrie VK B360-LCD cooler screen, raw USB
SUBSYSTEM=="usb", ATTRS{idVendor}=="374a", ATTRS{idProduct}=="a005", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Elgato Stream Decks (these ids only: not the Studio or the Pedal). Candela opens
# one only once you turn it on.
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="0fd9", ATTRS{idProduct}=="0060|0063|006c|006d|0080|0084|008f|0090|009a|00a5|00b3|00b8|00b9|00ba|00c6|00e4", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# VIRPIL Controls (VPC) joysticks, throttles and panels: any product id, as the
# VPC Configuration Tool can change it (Candela opens only the LED collection)
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="3344", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Logitech (formerly Saitek) X56 stick and throttle (these ids only)
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="0738", ATTRS{idProduct}=="2221|a221", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Creative Sound BlasterX G6 (this id only)
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="041e", ATTRS{idProduct}=="3256", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Elgato Wave microphones and interfaces (these ids only: not Elgato's other
# devices, nor a Wave in firmware-update mode, 0071 and 00c8). Linux only: on
# Windows Candela reaches the first-generation models through Elgato's driver.
SUBSYSTEM=="usb", ATTRS{idVendor}=="0fd9", ATTRS{idProduct}=="006e|0070|0098|007d|00a6|00b4|00b6|00c7|00ca", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
# Monitors' lighting: LG UltraGear 27GN950 and 38GL950G, MSI monitors (one id for
# many models), Cooler Master GM27-FQS and GM34-CWQ (these ids only)
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="043e", ATTRS{idProduct}=="9a8a|9a57", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="1462", ATTRS{idProduct}=="3fa4", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
SUBSYSTEM=="hidraw", ATTRS{idVendor}=="2516", ATTRS{idProduct}=="01bb|01bf", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
```

Then load the rules, unplug the devices and plug them in again (or reboot):

```sh
sudo udevadm control --reload-rules && sudo udevadm trigger
```

`TAG+="uaccess"` gives access to whoever is signed in at the PC itself. The rules name no group on purpose: since
systemd 258, udev skips a whole line whose group is missing, and Fedora, Arch and others have no `plugdev`.

### On a PC nobody sits at

A server you reach over SSH has nobody at the PC, so `uaccess` gives access to nobody. Give the devices to a group
instead. These lines make `plugdev` a system group if it isn't there yet (Debian and Ubuntu have it), add you to it and
give it every device the rules on this page mark with `CANDELA_DEVICE`:

```sh
sudo groupadd -rf plugdev && sudo usermod -aG plugdev $USER
echo 'ENV{CANDELA_DEVICE}=="1", GROUP="plugdev"' | sudo tee /etc/udev/rules.d/61-candela-group.rules
```

Then load the rules as above and log in again. Make the group with `-r` as shown, because udev only takes a system group.

For most devices that is all. The rest of this page is about single devices, so you only need the sections about yours.
Where one says "the `0b05` line", it means the rule above with that vendor id, the first half of a USB id such as
`0b05:1c83`. `lsusb` lists the ids of your devices.

## LCD screens

The rules above cover the LCD screens Candela drives. The list says which of the lines each screen uses, a `hidraw`
line, a `usb` line (raw USB) or both:

- ASUS ROG Crosshair X870E Extreme LCD (`0b05:1c83`) and X870E Glacial LCD (`0b05:1d93`): the `0b05` `hidraw` line for
  the hardware monitor, wallpapers and brightness (HID interface 1), and the `usb` lines for uploading wallpapers to the
  flash (raw USB, interface 0). Without the `usb` lines everything but the flash upload works.

  Updating the Extreme panel's firmware also needs the `usb` line for `1c82`, the id the panel has in update mode.
  Without that line Candela can't reach the panel once it switches, and a panel left in update mode can't be restored
  without root. The panel's HID interface is covered by the `hidraw` line for `0b05` in that mode too.
- ASUS ROG Ryujin II (`0b05:1988`) and Ryujin III Extreme (`0b05:1bcb`): the `0b05` `hidraw` line for the requests (HID
  interface 1), and their `usb` line for the pictures. Candela claims interface 0 only, so the kernel's `rog_ryujin`
  driver stays bound.
- Lian Li HydroShift LCD, Galahad II LCD and Galahad II Vision (`0416:7398`, `7399`, `739a`, `7391`, `7395`): the
  `0416:73xx` `hidraw` line.
- Lian Li screens on raw USB, all on the `1cbe` line: HydroShift II LCD Circle and Square and the HydroShift II OLED
  Curve (`1cbe:a021`, `a034`, `a068`), the Lancool 207 Digital (`a065`), the Universal Screen 8.8″ (`a088`), the Vision
  9.2″ (`a092`), the TL Flex LCD and SL Infinity Flex LCD (`a018`, `a019`) and the UNI FAN SL V3 and TL V2 wireless LCD
  fans (`0005`, `0006`). The HydroShift II LCD's pump and fans use the same device. While Candela runs, it claims the
  device's interfaces and detaches any kernel driver from them, which needs nothing but access to the device.
- The Universal Screen 8.8″'s LED ring (`0416:8050`): the `0416:80xx` `usb` line.
- Lian Li UNI FAN TL LCD (`04fc:7393`, one per fan): the `04fc` `hidraw` line.
- Thermalright's cooler screens on HID (`0416:5302`, 240×240 to 1280×480, and the 480×480 one on `0418:5304`): the
  `0416` and `0418:5304` `hidraw` lines.
- Thermalright's cooler screens on raw USB (`87ad:70db`, `0416:5406` and the wide Trofeo Vision `0416:5408`): the `87ad`
  line and the `0416:5406|5408` line.
- Thermalright's digital cooler displays, such as the Assassin X 120 R Digital, the Peerless Assassin 120 Digital and
  the LF series (`0416:8001`): the `0416` `hidraw` line. They show values rather than pictures and appear among the
  screens.
- Thermalright's cooler screens that are a USB disk (`0402:3922`, such as the Frozen Warframe 420 Black ARGB's): the
  `0402` line, which covers no other disk. It gives access to the disk's SCSI node, `/dev/sg*`. If there is no such
  node, load the kernel's `sg` module (`sudo modprobe sg`). The kernel's storage driver stays bound and shows the screen
  as an empty disk, so don't format it.
- MSI's MEG Coreliquid S360 (`0db0:9ba6` or `1462:9ba6`) and S280 (`0db0:75b6`) and Coreliquid X360 (`5259`) and X240
  (`c7b2`): the `0db0` and `1462` `hidraw` lines that list them. They show a page of values rather than pictures.
- Turing (TURZX) screens that are a USB device of their own (`1cbe:0028`, `0046`, `0050`, `0080`, `0088`, `0092`, `0123`
  and their relatives): the `1cbe` `usb` line.
- NZXT Kraken Z53 to Z73, Kraken 2023, 2023 Elite, 2024 Elite and 2024 Plus (`1e71:3008`, `300e`, `300c`, `3012`,
  `3014`): the `1e71` `hidraw` line for the requests, which the cooler's pump, fans and lighting use too, and the `1e71`
  `usb` line for the pictures. Candela claims the cooler's vendor interface 0, never its HID interface. Without the
  `usb` line the screen only shows its own liquid temperature, as the Kraken Z53 to Z73 and the Kraken 2023 on firmware
  1 always do.
- DeepCool's digital status displays on coolers and cases: the `3633` `hidraw` line, which lists their ids. The CH510
  Mesh Digital (`34d3:1100`) has the `34d3` line, which also checks the case's product string.
- DeepCool's picture screens LM240 and LM360 (`3633:0026`), SPARTACUS (`0027`) and LT360 VISION (`002e`): the `3633`
  `usb` line. Candela claims interface 0 only.
- ID-COOLING's FX240 LCD and FX360 LCD (`2000:3000`): the `2000` `hidraw` line, which also checks the screen's product
  string.
- Valkyrie's VK B360-LCD (`374a:a005`): the `374a` `usb` line.
- Thermaltake's screens on the Tower 500 (`264a:233d`), the RC Pro (`232a`) and the Toughliquid Ultra and Floe RC Ultra
  (`2328`): the `264a` `hidraw` line.
- Elgato Stream Decks: the `0fd9` `hidraw` line, which lists their ids. On Linux two programs can open a deck at once
  and then draw over each other, so quit OpenDeck, Companion and the like before you turn a deck on in Candela.

Only one program can drive a screen. Quit L-Connect (under Wine), lian-li-linux, thermalright-lcd-control, liquidctl,
CoolerControl, DeepCool's own apps or similar tools first. If a screen's Screen tab (in Devices) shows an "interface
busy" error, something else still holds it.

To check a rule, find the device with `lsusb` and look at who may open its node, for example with
`ls -l /dev/bus/usb/001/007` or `ls -l /dev/hidraw*`.

## Lian Li wireless fans (L-Wireless SYNC controller)

The controller is two raw USB devices, a transmitter (`0416:8040`, or `1a86:e304` on the second version) and a receiver
(`0416:8041`, or `1a86:e305`). The `0416:80xx` and `1a86:e30[45]` lines above cover both. The `1a86:2107` line is for
the second version's HID companion, which Candela doesn't use.

Every wireless device Candela drives goes through these two dongles, so none needs a rule of its own. That goes for UNI
FAN SL-INF, SL V3, TL and CL Wireless fans, FLEX and P28 V2 fans, HydroShift II Wireless, Strimer Plus Wireless, LANCOOL
217 INF and Vector V150 INF, and the lighting of the Universal Screen 8.8″ Wireless. A screen that is also on a USB
cable needs its line from [LCD screens](#lcd-screens).

Candela claims both dongles while it drives the devices, so quit L-Connect (under Wine), lian-li-linux or similar tools
first. An "in use by another program" note means something else still holds them. The driver is experimental, so turn on
**Experimental drivers** to use it.

## Lian Li FLEX and P28 V2 fans on their own USB cable

Each cable is a raw USB device (`43a8:0101` to `43a8:0107`), covered by the `43a8` line above. Candela claims its only
interface and detaches no kernel driver. Quit lian-li-linux and similar tools first. While the same fans are driven
through an L-Wireless controller, Candela sends nothing by cable, and the device says so. The driver is experimental, so
turn on **Experimental drivers** to use it.

## Elgato Wave microphones and interfaces

On Linux, Candela changes the Wave devices' own settings with USB control transfers: gain, mute, headphone level, the
Wave XLR's ring colours and the Wave Neo's light. (On Windows it reaches the first-generation models through Elgato's
driver, which Wave Link installs, and needs no rule.)

The `0fd9` `usb` line above covers the nine devices Candela knows: Wave:1 (`006e`), Wave:3 (`0070`), Wave Neo (`0098`),
Wave XLR (`007d`), XLR Dock (`00a6`), Wave:3 MK.2 (`00ca`), Wave XLR MK.2 (`00b6`), XLR Dock MK.2 (`00c7`) and Wave XLR
Pro (`00b4`). A Wave in firmware-update mode (`0071`, `00c8`) is never opened.

The sound stays with the kernel's audio driver. Candela claims only the settings interface (interface 3; nothing on the
Wave Neo), detaches no kernel driver and resets nothing. Only one program can hold that interface, so quit other tools
for Wave devices first. If a note says that another program is using the device's settings, something else still holds
it, and Candela tries again each time it reads them. The driver is experimental, so turn on **Experimental drivers** to
use it.

## HID LampArray devices (Dynamic Lighting)

The HID LampArray module drives keyboards, mice and lights of any maker that work with Windows' Dynamic Lighting. The
rules above don't cover these, so give each device a line of its own. This command finds its ids. It lists the bus,
vendor and product id and the name of every HID device:

```sh
grep -h "HID_ID\|HID_NAME" /sys/class/hidraw/*/device/uevent
```

A line `HID_ID=0003:00001234:0000ABCD` means vendor `1234` and product `ABCD`. (The bus `0003` is USB, `0005` Bluetooth,
`0018` built in.) Add a line like this one to `/etc/udev/rules.d/60-candela.rules`, with your device's ids in capital
letters, then reload the rules as above:

```udev
# A HID LampArray device by its ids, over USB, Bluetooth or built in
SUBSYSTEM=="hidraw", KERNELS=="*:1234:ABCD.*", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
```

Candela opens such a device only once you turn on the HID LampArray module and **Experimental drivers**, and only if no
other module drives it.

## Razer devices

The `1532` line covers every Razer device Candela drives. That includes the receivers, the Chroma Addressable RGB
Controller's second interface, the keyboards of Blade and Book laptops, the Kraken headsets (their interface 3 or 5),
the speakers and the Chroma accessories.

OpenRazer's kernel modules (`razerkbd`, `razermouse`, `razeraccessory`, `razerkraken`) leave the hidraw nodes in place,
so they don't stand in the way. Its daemon (`openrazer-daemon`) sets effects of its own, though. Stop it while Candela
lights Razer devices, or the two overwrite each other. The same goes for razer-laptop-control's daemon on a Blade. The
driver is experimental, so turn on **Experimental drivers** to use it.

## Corsair HXi and RMi power supplies

The `1b1c` line covers them. Linux has a driver of its own for these power supplies (`corsair-psu`). While it is bound
to one, Candela leaves that power supply alone, and the kernel's readings of it (hwmon `corsairpsu`) are on the Sensors
page as "Corsair PSU". Candela opens the power supply itself only when no kernel driver has it, and then only reads it.
The driver is experimental, so turn on **Experimental drivers** to use it.

## Corsair's older Asetek coolers

The Hydro H80i GT, H100i GTX, H110i GTX, H80i v2, H100i v2, H115i and the H80i, H100i, H115i and H150i PRO are not HID
devices. They need the `SUBSYSTEM=="usb"` line for `1b1c` above, which names only their ids. No kernel driver binds
them.

Candela takes the cooler for each exchange and lets go of it afterwards. It never takes it from another program: while
liquidctl, OpenRGB or another tool has the cooler, Candela says it is in use and leaves it alone. The driver is
experimental, so turn on **Experimental drivers** to use it.

## HyperX devices

HyperX products use Kingston's vendor id (`0951`) and HP's (`03f0`). USB drives, printers, docks and HP's own keyboards
and mice have these too, so the two `hidraw` lines name each HyperX product by its id, never the whole vendor. The audio
devices of the QuadCast 2 (`03f0:07b4`) and QuadCast 2 S (`03f0:0d84`) are among them. Candela only reads their mute
report, so the lights go dark while the mic is muted, and never writes to them. The kernel's `hid-hyperx` driver, which
turns that report into a mute key, doesn't stand in the way.

The lights of the QuadCast S (and possibly the DuoCast and QuadCast 2) sit on an interface without a `hidraw` node.
Candela then sends their colours as USB control transfers on that interface, which the two `usb` lines allow. It claims
only that interface and detaches no kernel driver from any of the mic's interfaces. Only one program can drive the
lights at a time, so quit OpenRGB or any other program that sets them first. The driver is experimental, so turn on
**Experimental drivers** to use it.

## ROCCAT and Turtle Beach keyboards and mice

The `1e7d` and `10f5` lines cover these devices:

- Keyboards: the Magma, the Turtle Beach Magma and the Magma Mini, the Pyro, the Vulcan 100, 120, 121, 122 and TKL, the
  Vulcan Pro and Vulcan TKL Pro (also the Japanese one), the Vulcan II, Vulcan II Max and Vulcan II Mini (under either
  maker's id) and the Turtle Beach Vulcan II TKL Pro (`10f5:5001`).
- The Turtle Beach KP7 keypad (`10f5:503a`).
- Two wireless devices, each on its cable and through its receiver: the Vulcan II Mini Air keyboard and the Kone Pro Air
  mouse.
- ROCCAT's mice on a cable: the Kone AIMO and AIMO 16K, Kone Pro, Kone XTD, Burst Core and Burst Pro.

Candela opens every hidraw node of a keyboard for a moment to read its report descriptor, which sends nothing, and keeps
two of them, interfaces 1 and 3 (4 on some boards). It opens the wired mice the same way until it finds the node that
takes their lighting. On the KP7 it opens interface 4, on the Vulcan II Mini Air interfaces 1 and 2, and on the Kone Pro
Air interface 1, or 2 of the receiver. The lines cover all of these.

eruption and vulcan-ii-linux, which run as services, drive these keyboards too (eruption also the mice). Stop them while
Candela lights the device, or the two overwrite each other. The driver is experimental, so turn on **Experimental
drivers** to use it.

## ARCTIC's and Razer's fan controllers

The `3904` line covers the ARCTIC Fan Controller, the `1532` line Razer's PWM PC Fan Controller (`1532:0f3c`). If your
kernel has a driver of its own for one of them, it makes a hwmon device for it. Candela then leaves the hidraw node
alone and shows the kernel's readings on the Sensors page, but doesn't set those fans. Both drivers are experimental, so
turn on **Experimental drivers** to use them.

## ASUS ROG Ryujin coolers

The `0b05` line covers them. Newer kernels have a driver of their own for these coolers (hwmon `rog_ryujin`). Candela
then leaves their speeds alone and shows the kernel's readings on the Sensors page. The driver is experimental, so turn
on **Experimental drivers** to use it.

## VIRPIL (VPC) joysticks, throttles and panels

The `3344` line covers every VPC device whatever its product id, because that id can be changed in the VPC Configuration
Tool and changes with some firmware updates and profiles. Candela opens only the hidraw node of the settings and LED
interface (interface 1, usage page `FF00`), never the joystick's, and sends it nothing but live LED colours.

A device that restarts comes back as a new node, for example after a save in the Configuration Tool, a firmware update
or a replug. The rule covers that too. Wine and Proton processes that saw the controller may keep its old hidraw nodes
open, though, and after many restarts the LED interface can come back without a hidraw node. Candela then doesn't find
it until you close those processes and replug the device.

Close the VPC Configuration Tool (under Wine) and other LED tools while Candela lights the device. The driver is
experimental, so turn on **Experimental drivers** to use it.

## VIA and Vial keyboards

The VIA and Vial keyboards module drives keyboards of any maker whose QMK firmware speaks VIA. The rules above cover
only the Sharkoon keyboards it lists by name. The kernel can't tell a VIA keyboard from any other HID device, so there
is no rule for all of them. Never add one that opens every hidraw device.

Keyboards with Vial firmware carry `vial:f64c2b3c` in their USB serial number. This line covers all of them:

```udev
# Keyboards with Vial firmware, by the marker in their serial number
SUBSYSTEM=="hidraw", ATTRS{serial}=="*vial:f64c2b3c*", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
```

For any other VIA keyboard, find its ids as for HID LampArray devices above and add a line with them (capital letters):

```udev
# A VIA keyboard by its ids
SUBSYSTEM=="hidraw", KERNELS=="*:1234:ABCD.*", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
```

Candela opens these keyboards only once you turn on the module and **Experimental drivers**. By itself it asks only Vial
keyboards and the listed ones. Any other keyboard gets nothing from Candela until you also add a device rule for it in
the module (see the module's page).

## WireView Pro II (USB serial)

The WireView Pro II is a USB serial device (`/dev/ttyACM*`, USB id `0483:5740`). The rule below gives you access to
it and keeps ModemManager away, which probes new serial devices with AT commands that the WireView would read as
garbage commands. Save this as `/etc/udev/rules.d/60-candela-wireview.rules`:

```udev
# Thermal Grizzly WireView Pro II: user access, and keep ModemManager away
SUBSYSTEM=="tty", ATTRS{idVendor}=="0483", ATTRS{idProduct}=="5740", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660", ENV{ID_MM_DEVICE_IGNORE}="1"
```

Then load the rules and replug the device. If `wireviewd`
(from wireview-hwmon) is running, Candela leaves the port alone and reads its values from hwmon instead.

## Turing Smart Screens (USB serial)

Turing Smart Screens and XuanFang panels are USB serial devices (`/dev/ttyACM*` or `/dev/ttyUSB*`). Candela only opens a
port whose USB ids and serial number name one of them:

- `1a86:5722` with serial number `USB35INCHIPS`, `USB35INCHIPSV2` (Turing 3.5″) or `2017-2-25` (XuanFang 3.5″).
- `1d6b:0106`, `1d6b:0121` or `0525:a4a7` with serial number `20080411`: the 5″, 8.8″ and 2.1″ screens. While asleep
  they are `1a86:ca21`, `ca50` or `ca88`. Opening the port wakes them, and nothing is written.

Save this as `/etc/udev/rules.d/60-candela-turing.rules`:

```udev
# Turing Smart Screens and XuanFang panels: user access, and keep ModemManager away
SUBSYSTEM=="tty", ATTRS{idVendor}=="1a86", ATTRS{idProduct}=="5722", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660", ENV{ID_MM_DEVICE_IGNORE}="1"
SUBSYSTEM=="tty", ATTRS{idVendor}=="1a86", ATTRS{idProduct}=="ca21|ca50|ca88", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660", ENV{ID_MM_DEVICE_IGNORE}="1"
SUBSYSTEM=="tty", ATTRS{serial}=="20080411", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660", ENV{ID_MM_DEVICE_IGNORE}="1"
```

Then load the rules and replug the screen. Quit
turing-smart-screen-python, the maker's app (under Wine) or anything else that holds the port first. The driver is
experimental, so turn on **Experimental drivers** to use it.

## HYTE Nexus hubs and MOZA wheel bases (USB serial)

HYTE's NP50 hub and THICC Q60 and Q80 coolers, and MOZA's wheel bases and Universal Hub, are USB serial devices
(`/dev/ttyACM*`). Candela opens only the ports of exactly these ids and nothing else of HYTE's or MOZA's. HYTE's Smart
Hub and bootloader, MOZA's pedals and a base's joystick, which takes the force feedback, all stay closed. Save this as
`/etc/udev/rules.d/60-candela-serial.rules`:

```udev
# HYTE Nexus Portal NP50, THICC Q60 and Q80: user access, and keep ModemManager away
SUBSYSTEM=="tty", ATTRS{idVendor}=="3402", ATTRS{idProduct}=="0901|0400|0403", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660", ENV{ID_MM_DEVICE_IGNORE}="1"
# MOZA wheel bases and the Universal Hub
SUBSYSTEM=="tty", ATTRS{idVendor}=="346e", ATTRS{idProduct}=="0000|0010|0002|0012|0004|0014|0005|0015|0006|0016|0020", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660", ENV{ID_MM_DEVICE_IGNORE}="1"
```

Then load the rules and replug the device. Only one program
can use such a port, so quit OpenRGB or np50ctl for a HYTE hub, and boxflat for a MOZA base. The drivers are
experimental, so turn on **Experimental drivers** to use them.

## Corsair AXi power supplies (USB serial and raw USB)

Candela reads the AX760i, AX860i and AX1200i (on the Corsair Link dongle) and the AX1500i through the serial port that
the kernel's cp210x driver makes for them (`/dev/ttyUSB*`). It reads the AX1600i, and an AX1500i without that driver,
over raw USB, and never unbinds a driver. The AX850i, AX1000i and AX1300i aren't read. Add these lines to
`/etc/udev/rules.d/60-candela-serial.rules`:

```udev
# Corsair AXi power supplies: the Corsair Link dongle and the AX1500i (serial port)
SUBSYSTEM=="tty", ATTRS{idVendor}=="1b1c", ATTRS{idProduct}=="1c00|1c02", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660", ENV{ID_MM_DEVICE_IGNORE}="1"
# The AX1500i and the AX1600i (raw USB)
SUBSYSTEM=="usb", ATTRS{idVendor}=="1b1c", ATTRS{idProduct}=="1c02|1c11", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"
```

Then load the rules and replug the power supply's USB cable, as above. While Open
Link Hub runs, Candela leaves the power supply alone. If cpsumon or another program reads it at the same time, that
program may get its answers mixed with Candela's. The driver only reads. It is experimental, so turn on **Experimental
drivers** to use it.

## HyperX Cloud wireless headsets

The two HyperX lines above cover the dongles of these headsets:

- Cloud II Wireless (`0951:1718`, `0951:0b92`, `03f0:018b`, `03f0:0696`)
- Cloud Flight S (`0951:16ea`, `16eb`)
- Cloud Stinger 2 Wireless (`03f0:0d93`)
- Cloud II Core Wireless (`03f0:069f`, `0995`)
- Cloud III Wireless (`03f0:05b7`, `0c9d`)
- Cloud III S Wireless (`03f0:06be`, `02cc`)
- Cloud Alpha Wireless (`03f0:1743`, `1765`, `098d`)
- Cloud Flight Wireless (`03f0:0e90`, `0951:1749`, `16c4`, `1723`)

The driver is experimental, so turn on **Experimental drivers** to use it. Quit HyperHeadset or any other program that
asks the headset first, because the two would take each other's replies.

The Cloud III S Wireless' dongle also needs a kernel setting. Linux asks a new USB device for the first 9 bytes of its
configuration, where Windows asks for 255. After that the dongle passes on nothing the headset reports, so no battery,
no connection and no settings, until it loses power. Sound, the microphone and commands still work, but Candela can't
tell that the headset is on, and keeps your changes for when it can.

The USB quirk `r` makes Linux ask for 255 bytes too. Linux 7.2 and later know it, and so do 7.1.9 and later 7.1
releases. Older kernels ignore it without a word. Check with `lsusb` which id the dongle has and run this with `06be` or
`02cc`. Then unplug the dongle, wait about five seconds and plug it in again:

```sh
echo 03f0:06be:r | sudo tee /sys/module/usbcore/parameters/quirks
```

That lasts until the next reboot. To keep it, add `usbcore.quirks=03f0:06be:r` (or `usbcore.quirks=03f0:02cc:r`) to the
kernel command line in the way your boot loader does it. A file in `/etc/modprobe.d/` doesn't work where usbcore is
built into the kernel, as on Arch. This comes from HyperHeadset's issue 36
(<https://github.com/LennardKittner/HyperHeadset/issues/36>), whose author plans to get the quirk into the kernel so
that no setting is needed.

## HyperX Cloud Alpha 2, Alpha S, Cloud III and Core headsets

The two lines for these headsets cover:

- the Cloud Alpha 2 Wireless' base station (`03f0:08be`, its controller; Candela never opens the audio device
  `03f0:0abe`)
- the Cloud Alpha S control box (`0951:16ed`)
- the wired Cloud III (`03f0:089d`, `03cc`, `0ace`)
- the dongles of the Cloud Core Wireless (`0951:173f`) and the Cloud Stinger Core Wireless (`0951:170b`)

The driver is experimental, so turn on **Experimental drivers** to use it. Quit HeadsetControl, nogenuity and the Alpha
2 dock widget first. They ask the same headsets and would take Candela's replies, or stream the Alpha 2's ring at the
same time.

The Cloud Alpha S answers through input reports on request, which programs can get from Linux 5.11 on. If the
`hid-hyperx-stinger` kernel module has the Stinger Core Wireless' dongle, Candela sends it nothing and shows the battery
the module reports.

## RAM and GPU lighting (SMBus / I²C)

RAM sticks and some GPUs are controlled over SMBus/I²C (`/dev/i2c-*`). That needs the `i2c-dev` module and access to the
I²C devices:

```sh
echo i2c-dev | sudo tee /etc/modules-load.d/i2c-dev.conf
echo 'KERNEL=="i2c-[0-9]*", TAG+="uaccess", ENV{CANDELA_DEVICE}="1", MODE="0660"' | sudo tee /etc/udev/rules.d/60-candela-i2c.rules
sudo udevadm control --reload-rules && sudo modprobe i2c-dev && sudo udevadm trigger --subsystem-match=i2c-dev
```

On a PC nobody sits at, the group from [On a PC nobody sits at](#on-a-pc-nobody-sits-at) covers these too.

The rule covers the graphics cards of every maker. NVIDIA's driver adds the card's I²C adapters by itself, and amdgpu
adds a Radeon card's from Linux 6.15.

On AMD boards the RAM sits on the `i2c-piix4` bus. Some boards also need the kernel parameter
`acpi_enforce_resources=lax`.

The "RGB memory sticks" module uses the same rule and needs none of its own. It is for G.Skill, TeamGroup and GeIL
sticks with ENE lighting chips, T-Force Xtreem, Corsair DDR4, Kingston FURY (still colours only) and HyperX. You install
it yourself, and each family has a switch of its own that is off until you turn it on.

The module learns the sticks' makers from the firmware's memory table, which Linux lets only root read
(`/sys/firmware/dmi/entries/17-*/raw`), and from the SPD files of the kernel's `ee1004` (DDR4) and `spd5118` (DDR5)
drivers where those are bound. It never reads a stick's SPD over the bus itself. When neither source names a maker it
covers, it probes nothing and says so in its notes.

If a game's anti-cheat might object to SMBus access, add a rule for that game on the **Profiles** page and choose these
devices under **Pause** (`pause_devices` of `games.auto_profiles` in the configuration). While the game runs, Candela
hands them back to their own hardware effect and leaves the bus alone. See [Give a device to another
program](guide/profiles.md#give-a-device-to-another-program).

## NVIDIA cards' lighting zones (NVAPI)

NVIDIA cards whose driver lists lighting zones, such as the Founders Edition cards, are lit through NVIDIA's own driver
and not over `/dev/i2c-*`, so they need no udev rule, group or kernel module. Candela loads `libnvidia-api.so.1`, which
NVIDIA's driver ships from release 525 on. With an older driver (or nouveau) the device search says the library is
missing. Cards without lighting zones are left alone.

## Motherboard fan headers (Super I/O)

On Linux, Candela drives the motherboard's own fan headers through the kernel's drivers for the board's Super I/O chip,
never through its I/O ports. These are the drivers and chips:

- `nct6775` for the Nuvoton NCT6779D and NCT6791D to NCT6799D.
- The kernel's `it87` for the ITE IT8613E, IT8620E, IT8628E, IT8689E, IT8721F, IT8728F, IT8771E and IT8772E (the first
  chip of a board).
- The kernel's `nct6683` for MSI's NCT6687D on MSI boards. This one is experimental, and covers the headers that driver
  offers a `pwmN_enable` file for.

The driver has to be loaded already, and the chip's fans and temperatures then show among the sensors. Candela never
loads or configures it. The headers of other chips are only read: the NCT6683D and NCT6686D, the NCT6687D under the
out-of-tree nct6687 driver, the second ITE chip, Fintek and older chips. So are those of every ITE chip while the
out-of-tree it87 driver is loaded.

Reading needs no rule. To set a header, Candela writes its `pwmN_enable` and `pwmN` files, which only root may write.
This rule lets the `fans` group write those two files of the chips above and nothing else of them, so not the board's
fan curves. Save it as `/etc/udev/rules.d/60-candela-fans.rules`:

```udev
# Motherboard fan headers: pwmN and pwmN_enable of the Super I/O chips Candela drives
ACTION=="add", SUBSYSTEM=="hwmon", ATTR{name}=="nct6779|nct6791|nct6792|nct6793|nct6795|nct6796|nct6797|nct6798|nct6799|it8613|it8620|it8628|it8689|it8721|it8728|it8771|it8772", RUN+="/bin/sh -c 'cd /sys$devpath && for f in pwm[1-7] pwm[1-7]_enable; do [ -e $$f ] && chgrp fans $$f && chmod g+w $$f; done'"
# MSI's NCT6687D, only under the kernel's nct6683 driver: headers 1 to 8, or 1, 2 and 11 to 16
ACTION=="add", SUBSYSTEM=="hwmon", ATTR{name}=="nct6687", DRIVERS=="nct6683", RUN+="/bin/sh -c 'cd /sys$devpath && for f in pwm[1-8] pwm[1-8]_enable pwm1[1-6] pwm1[1-6]_enable; do [ -e $$f ] && chgrp fans $$f && chmod g+w $$f; done'"
```

Then create the group, add yourself to it and apply the rule:

```sh
sudo groupadd -f fans && sudo usermod -aG fans $USER
sudo udevadm control --reload && sudo udevadm trigger --subsystem-match=hwmon --action=add
```

Log in again for the group to apply. Turn on the **Motherboard fans** module and **Experimental drivers**. Candela only
writes a header once you pick a mode for it on the Cooling page. fancontrol, CoolerControl and other fan programs write
the same files, and only one program should control a header.
