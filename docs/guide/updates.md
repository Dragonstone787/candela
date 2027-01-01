# Updates

Candela looks for a new version after it starts and then every six hours, and installs it by itself, but never while a
game is running. The lights pause for a few seconds during an update.

## Update by hand

Turn off **Install automatically**. When there is a new version, a notice with **What's new** and **Install now** shows
up on every page.

**Later** puts the new version off for a week. If you don't want it at all, choose **Skip this version** in **Settings ›
Updates**, behind the **⋯** next to **Install**. Both count for that one version only.

In a terminal, `candela update` looks for a new version and `candela update --install` installs it.

## Go back to an older version

1. Open **Settings › Updates** and click **Choose…** next to **Other versions**.
2. Click **Go back** next to the version you want. Candela says so if something is known to be wrong with it.
3. If there is a backup from that version, you can tick **With the settings from …**. Without it, you keep today's
   settings, as far as the older version knows them.

Candela then stays on that version until you update again. **Other versions** lists every version you can go back to.

## Get new things earlier

Set **Channel** to **Beta**, and expect some rough edges. When you go back to **Stable**, you keep the beta until the
next stable version comes out.

## If an update goes wrong

If the new version doesn't answer within a minute, Candela goes back to the old one by itself and tells you. It doesn't
try the failed version again unless you click **Install**. Please [report it](troubleshooting.md#report-a-problem) when
that happens.

If you went back with an older version's settings and that version doesn't work, the note under **Settings › Updates**
names the backup made just before going back. Your settings from before are in it.

Your settings were backed up before the update. [Settings and backup](settings-and-backup.md#get-an-older-setup-back)
explains how to get them back.

After you have gone back to an older version, the settings it doesn't know are missing. They are still in a file next to
`config.json`, named `config.v6.json` or similar. To use them again with the newer version, quit Candela, delete
`config.json` and give the other file that name.

## Good to know

Candela checks every download against its checksum and Candela's signature. **Not signed** means that the build you're
running can't check a signature.

On a weak connection a download that breaks off goes on where it stopped at the next try. Candela tries it again by
itself after an hour, then after 6 and 24 hours, and then once a day.

If Candela is installed for all users but runs without administrator rights, it can't replace its own files. Click
**Install with administrator rights** and confirm.

## If it doesn't work

If a new version is ready but isn't installed, a game is running or **Install automatically** is off. If a version you
know about isn't offered, you put it off or skipped it. You can still install it in **Settings › Updates**.

GitHub answers 60 requests an hour from one internet connection, and other programs and computers on it count too. When
they are used up, **Settings › Updates** says so and when it works again. Candela waits until then.
