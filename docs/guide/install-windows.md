# Install on Windows

You need 64-bit Windows 10 or 11.

1. Download **Candela-Setup.exe** from the [releases page](https://github.com/Dragonstone787/candela/releases) and run
   it.
2. Windows may warn you about an unknown publisher, because Candela isn't code-signed. Click **More info**, then **Run
   anyway**.
3. Tick **Install for all users of this PC** if you want RAM lighting, motherboard fans, the CPU temperature or graphics
   card tuning. Otherwise leave it unticked.
4. Click **Install**, then **Finish**.

From now on, Candela starts with Windows. Go on with the [first steps](first-steps.md).

## Give Candela administrator rights

This is only needed for RAM lighting, motherboard fans, the CPU temperature, graphics card tuning and a few smaller
things.

1. Candela has to be installed for all users, as above. If it isn't, run Setup again and tick the box. Your settings
   stay.
2. Go to **Settings › General**. Under **Start-up**, set **Start with Windows** to **With administrator rights
   (recommended)**. Windows asks for permission once.
3. Click **Restart with administrator rights**.
4. Go to **Settings › This PC › Components** and install **PawnIO**, the signed driver Candela uses to reach these
   parts.

If you can't choose administrator rights, the text below the setting says why. Usually Candela is installed only for
you, or your Windows account isn't an administrator.

Candela has to be installed for all users because, with these rights, it may only run from a folder that other programs
can't change. That folder is `C:\Program Files\Candela`. Without the tick, Candela goes into
`%LOCALAPPDATA%\Programs\Candela`.

## Close other lighting programs

Only one program at a time can control a device. Closing the other program's window often isn't enough, because it keeps
running in the background. The **Devices** page shows the lighting programs Candela finds. **Stop** ends a program now,
and **Stop and keep off** also keeps it from starting with Windows. You can undo that under **Settings › This PC › Other
lighting programs**.

## The window and the icon in the taskbar

A service in the background does the work, so your lights and fans keep going when you close the window. The icon in the
taskbar opens it again. If you don't see the icon, look under the **^** arrow.

The icon's right-click menu has two ways to quit. **Quit** only removes the icon, while **Quit Candela (hand devices
back)** really stops everything. Please don't end **Candela Service** in Task Manager, because some devices then keep
waiting for colours until you power them off and on.

## If Setup complains

If Windows blocks Setup and there is no **Run anyway**, Smart App Control is on, as on many newer PCs with Windows 11. It
lets no program through that it doesn't know, and Microsoft offers no exception for a single one. You can switch it off
in the Windows Security app under **App & browser control**, but that lowers the protection of the whole PC, and not
every PC lets you switch it on again. If you'd rather keep it, you can't use Candela on this PC yet.

If Setup says that it doesn't need administrator rights and stops, start it with a normal double-click. It asks for the
rights itself when it needs them. If it says that the folder holds files that aren't Candela's, choose an empty folder.

If Candela opens in something that looks like a browser, the Microsoft Edge WebView2 Runtime is missing. You can install
it under **Settings › This PC › Components**.

Setup's log is `%LOCALAPPDATA%\candela\setup.log`. For anything else, see [Troubleshooting](troubleshooting.md).

## Uninstall

Uninstall Candela in Windows under **Settings › Apps › Installed apps**. Tick **Also remove my settings** if you want
them gone too, together with the backups, logs, history and device captures, which otherwise stay. If Candela was
installed for all users, that box is missing. Run `uninstall.exe` in Candela's folder to
get it.

Other lighting programs that Candela kept from starting with Windows start with it again after the uninstall. If
one can't be turned back on, the last page names it, and you can switch it on in its own settings or in Task Manager.

## Without the installer

`candela-windows-x64.zip` holds the same files. Unpack it into a folder your account can write to and double-click
`candela.exe`. Candela can't have administrator rights this way.

You can also run Setup from a script. `--dir` sets the folder when you install only for yourself, and `--no-start` keeps
Candela from opening afterwards. If the new files can't be put in place, Setup starts the version you had again either
way.

```
Candela-Setup.exe --silent [--all-users | --dir FOLDER] [--no-start]
uninstall.exe --silent [--remove-settings]
```

## Several people on one PC

When Candela is installed for all users, every Windows account has its own settings, but only one Candela can drive the
hardware at a time. If the first account is still signed in, the second Candela tells you whose is running and stops.
