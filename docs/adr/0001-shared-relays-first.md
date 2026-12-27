# Start on Tailscale's shared Tailcat relays

A browser cannot open a UDP socket, so every transfer that touches a browser goes through a DERP
relay. We use the public Tailcat relays, which are free and end-to-end encrypted but rate-limited
and without an uptime promise. There is no data cap, but large videos are slow on the web.

Rejected for now: our own relay on a VPS (faster, but a monthly bill and the VPS's own traffic cap)
and direct WebRTC (fastest, but nobody has browser-to-native Tailcat over WebRTC yet, so we would
own that protocol). The relay map is one constant, so moving to our own relay needs no redesign.
