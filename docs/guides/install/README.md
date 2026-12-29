# Install the desktop app

How to download, open and run the Coffret desktop app from a GitHub Release,
without building anything. Bundles are published for macOS (Apple silicon
only; Intel Macs are not supported) and for Ubuntu and other Debian-based
distributions (x86_64, as a `.deb`). The macOS app is signed only ad hoc —
with no Developer ID, and not notarized by Apple — so its first launch needs a
one-time workaround; the `.deb` is not signed.

- **[macOS](macos.md)** — the `.dmg`, and getting past Gatekeeper
- **[Ubuntu](ubuntu.md)** — the `.deb`

Coffret is in pre-alpha development: data formats may change without backward
compatibility between releases (see the README's status).

## What the app does

The app asks for a Library and its Passphrase in a small window of its own,
starts the server in its own process, and shows the explorer in a window of
its own. Once a Library is open the Passphrase window goes away; closing the
explorer's window hides it, and the app stays running with a tray icon, which
opens the explorer again, unlocks the Library once it has locked itself, or
quits. Only one copy runs at a time: launching it again brings the explorer
back. Quitting ends the server, which locks the Library. Links the explorer
opens in a new window, such as Google's consent page, open in your default
browser. [Environments](../environments.md#the-desktop-app) describes it in
full.

On Linux the tray icon needs something on the desktop that hosts one; GNOME
does only with an extension such as *AppIndicator and KStatusNotifierItem
Support*, which Ubuntu's desktop ships enabled as *Ubuntu AppIndicators*.
Without one there is no tray icon: quit the app with Ctrl+Q in its window, or by
closing the explorer's window. Where this guide says to quit from the tray icon,
do that instead.

The app opens Libraries that already exist on the device, and joins one kept in
Google Drive where the device holds none ([below](#joining-a-library)). It does
not create one, join a second one, or join one kept in S3. That is done with
the `coffret` command line, which the bundles do not include: build it from a
checkout of this repository (see [Environments](../environments.md)), and point
it at the same state directory as the app (below).

## Joining a Library

On a device that holds no Library, the app's first window is a form that joins
one another device created in Google Drive. Have these at hand:

- **An OAuth client**, the registration in Google Cloud that Coffret reaches
  Google Drive through: its client ID, which ends in
  `.apps.googleusercontent.com`, and its client secret. Coffret
  ships no client of its own, and Google shows the Library only to clients of the
  Google Cloud project it was created through. In that project, the
  [Clients page](https://console.cloud.google.com/auth/clients) lists the clients
  there are and makes new ones. It has to be of the type *Desktop app*. Which to
  use is up to you:
  - *One made for this device.* No secret has to be
    carried between devices, and if the device is lost its client can be deleted
    without touching the others.
  - *The one another device uses.* Google shows a client secret in full only as
    it is made; if you did not keep it, add another with *Add Secret*, and leave
    the old one in place for the devices that use it.
- **The Recovery Code**, which `coffret init` printed as the Library was
  created, and which `coffret recovery-code` prints again on a device that holds
  the Library.
- **A new Passphrase**, for this device alone. It need not be the one another
  device uses, and is typed twice.

You need not know where in Google Drive the Library is: Coffret looks through the
Libraries of the account and takes the one your Recovery Code opens.
If it says that it found none, check the account you chose in the browser, the
OAuth client and the code; do not rename the Library's folder in Google Drive,
since Coffret looks for it by its name, `coffret-` and 16 characters after it.

Press *Join*, and Google's consent page opens in your default browser. Choose
the account that holds the Library and allow what it asks for; the window waits
meanwhile, opens the page again if you closed it, and can cancel. Then the
Library is joined: its file list is read, and the window shows how much of it was,
which takes the longer the more files there are. The explorer then opens on it, and
you are not asked for the Passphrase again. A join that is refused or cancelled, or whose
window you close, leaves nothing on the device; the form keeps the client, and
asks for the Recovery Code and the Passphrase again.

The files themselves stay in Google Drive until you open them, and this device
needs a folder to keep them in. Press *Choose a folder…* over the list, which
asks for one for the whole Library: a folder `books` of the Library is then kept
as `books` in it. To keep one folder of the Library somewhere else, open it before
that and choose a folder for it alone.

The window may have something to tell you before it opens the Library, which it
does once you press *Open the Library*. The Library is on the device by then:
close the window instead, and the app asks for its Passphrase the next time it
starts.

If the window said that the Library's name could not be read, Coffret tries again
each time it opens the Library. If the explorer still shows nothing once the network
is back, [the logs](#where-the-app-keeps-its-state) say why.

## Where the app keeps its state

The app keeps everything under the binaries' default state directory, the same
on both platforms:

| Variable | Directory |
|---|---|
| `XDG_STATE_HOME` set | `$XDG_STATE_HOME/coffret/` |
| otherwise | `~/.local/state/coffret/` |

It holds the Libraries on this device (`libraries/<library id>/`, each with
its settings, its Master Key under the Passphrase, and its catalog) and the
logs (`logs/`). A Library a build before Library names put there is in a
directory named after what this device called it. The first time this build
opens it — from the app or with a `coffret` command — it is given that name
and its directory is moved to its ID. An app started from the desktop or
the application menu is not given `COFFRET_STATE_DIR`, so it always uses this
directory; the
[Environments](../environments.md#two-state-directories) guide explains how
this differs from a checkout's development state directory.

## Updating

Download the bundle from the new Release and install it over the old one the
same way as the first time. Quit the running app from its tray icon first, and
start it again afterwards. The state directory is left as it is.

## Removing the app

Quit the app from its tray icon, then delete `/Applications/Coffret.app` on
macOS, or run `sudo apt remove coffret-desktop` on Ubuntu. Neither touches the
state directory. Delete that only if you mean to remove the Libraries on this
device along with the app: a Library's Master Key file is in it.

The app also keeps a directory of its own for the window's browser data (its
cache and the explorer's storage, nothing of a Library's): on macOS
`~/Library/Application Support/io.github.x7c1.coffret/`, and on Linux
`io.github.x7c1.coffret/` under `$XDG_CONFIG_HOME`, or under `~/.config`
where that is unset. Removing the app leaves it too; delete it along with the
app if you like.
