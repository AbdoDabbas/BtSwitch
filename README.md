# BtSwitch

Moves a Bluetooth headset between two Windows PCs. The interface is in English, Arabic and Turkish.

One PC is the **main PC**: it listens on the network. The other one connects to it.

## Setup
1. Pair the headset with both PCs in Windows settings.
2. Put `BtSwitch.exe` in its own folder on each PC and start it. The window opens on first start.
3. In the window of each PC:
   - **Name of this PC**: any name, it is shown on the other PC.
   - **Main PC address**: empty on the main PC; on the other PC, the address of the main PC.
   - **Password**: the same on both, at least 8 characters.
   - **Language**: English, العربية or Türkçe.
   - **Headset** (main PC only): pick it from the list or type its Windows name.
4. On the main PC only, in PowerShell as administrator:
   `New-NetFirewallRule -DisplayName BtSwitch -Direction Inbound -Protocol TCP -LocalPort 48555 -RemoteAddress LocalSubnet -Action Allow`

To start with Windows, put a shortcut to the program in `shell:startup`.

## Use
On either PC: **Move headset to this PC** (window or right-click menu), or `Ctrl+Alt+H`.
A left click on the icon opens the window.

## If the headset stops working on one PC
Right-click, then **Repair headset on this PC**. If that fails, remove the headset in Windows and pair it again.

## Security
- Use a random password of 16 characters or more. It is stored as plain text in `config.ini`.
- Messages are signed but not encrypted. Use it on your home network only.

## Log
Right-click, then **Open log** (`BtSwitch.log`, in English). It never contains the password.

## Build
`cargo build --release`, tests: `cargo test`

## Versions
- 0.9.0: English, Arabic and Turkish; own name for each PC. Update both PCs.
- 0.8.0: stability and security fixes, repair command, code split into modules.
- 0.7.0: faster switching.
