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

## Troubleshooting

Start here: update **both PCs to the same version**, press **Check connection**, then **Open log** on both PCs.
"In the app" means BtSwitch can fix it; "outside" means Windows, the network or the headset.

### Connection between the two PCs

| Problem | Fix |
|---|---|
| "Cannot reach ..." | In the app: check the main PC address and port. Outside: the main PC must be on, awake and running BtSwitch; both PCs on the same network; add the firewall rule from Setup. |
| A VPN is on (common on work PCs) | Outside: allow local network access in the VPN settings, or disconnect the VPN. If company policy blocks local traffic, BtSwitch cannot work while the VPN is on. |
| The main PC shows a VPN address as its own | Outside: run `ipconfig` and use the address of the Wi-Fi or Ethernet adapter. |
| It worked before, not after a restart or a day later | The router gave the main PC a new address. Outside: reserve a fixed address in the router. In the app: enter the new address on the other PC. |
| Guest Wi-Fi, or different subnets | Outside: put both PCs on the same normal network. Guest networks usually block PCs from seeing each other, and the firewall rule allows the local subnet only. |
| "Rejected a connection", "... closed the connection" or "did not answer" | In the app: enter the same password on both PCs and use the same version. |
| "Port ...: ..." at startup | Another program uses the port. In the app: choose another port on both PCs. Outside: change the port in the firewall rule too. |
| "The main PC is busy" / "A switch is already running" | Wait a few seconds and try again. |

### Headset and sound

| Problem | Fix |
|---|---|
| "The headset did not connect" | Outside: turn the headset on, keep it close, charge it, then try again. |
| "'...' is not paired with this PC" | Outside: pair it in Windows settings. In the app: choose the exact Windows name of the headset on the main PC. |
| "Choose the headset on the main PC first" | In the app: choose the headset on the main PC. The other PC learns it at the first switch. |
| Paired, but no sound on one PC | In the app: **Repair headset on this PC**. If that fails, outside: remove the headset in Windows and pair it again. |
| Connected, but sound still comes from the speakers | Outside: select the headset as the output device in Windows sound settings. |
| Poor, "phone call" sound quality | Windows switched to the hands-free mode because a program is using the microphone. Outside: close that program, or choose another microphone. |
| The headset keeps jumping to a phone or another device | Outside: turn off Bluetooth on that device, or remove the headset from it. |
| Switching is slow or fails now and then | Outside: update the Bluetooth driver on both PCs. In the app: send the logs, they show the time of each step. |
| "Bluetooth is off and could not be turned on" | Outside: turn off airplane mode and switch Bluetooth on. On a work PC, a company policy may prevent it. |
| "Bluetooth error N" | In the app: try again, then **Repair headset**. Outside: restart Bluetooth or the PC. |

### The program itself

| Problem | Fix |
|---|---|
| Windows warns or blocks the program when starting | The program is not code-signed. Outside: "More info", then "Run anyway", only for a copy you built or trust. On a work PC, ask IT if it stays blocked. |
| The icon is not visible | Outside: look under the `^` arrow next to the clock and drag the icon out. |
| "BtSwitch is already running" | Use the icon that is already there, or end `BtSwitch.exe` in Task Manager. |
| "Ctrl+Alt+H is used by another program" | Outside: close that program. The button and menu still work. |
| "Wait until the headset has moved" on Exit or Save | Wait for the switch to finish. |
| "The password needs at least 8 characters" | In the app: enter a longer password. 16 random characters or more is recommended. |
| Settings are not saved | Outside: put the program in a folder you can write to, not in `Program Files`. |
| Strange behaviour after editing `config.ini` | Close the program, delete `config.ini`, start again and enter the settings. |
| No notifications | Outside: allow notifications in Windows and turn off Do not disturb. The window shows the last message too. |
| Does not start with Windows | Outside: recreate the shortcut in `shell:startup`, especially after moving the program folder. |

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
