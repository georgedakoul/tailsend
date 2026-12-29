# On a PC a share pauses while the app is closed

The desktop app keeps a share only while its window is open, and brings it back with the same link at
the next start. A background service or a tray icon would keep links alive longer, but each of the
three systems needs its own, Linux desktops do not agree on a tray at all, and people expect a closed
program to be gone. Android differs because its notification makes a running share visible.

ADR 0007 adds a process that hears from friends while the window is closed. Shares still pause.
