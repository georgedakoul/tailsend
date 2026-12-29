# On a PC friends are heard while the app is closed, and shares are not served

ADR 0005 keeps nothing running after the window closes, and ADR 0006 has a friend hear of a folder when
they next open the app. In the first test between a real phone and a laptop that felt broken: the
folder was offered and nobody on the laptop knew.

So once someone has used Friends, the same program stays without a window after it closes and starts
with the computer (`platform/native/waiting.rs`). It talks with friends and shows a notification that
opens the window with the question. No server or push service is involved, and nothing arrives before
it is accepted, so the rest of ADR 0006 stands. It takes about 50 MB of memory, against 160 MB with a
window. A switch on the Friends page turns it off.

Shares still pause when the window closes. Serving them from something nobody sees would leave files
open to anyone with the link after the person believed they had closed it.

Only one process may use the keys. A window that starts leaves a request in the app's folder, the
waiting process sees it and ends, and the window takes the lock.

A visit between friends now carries what both sides offer. Before, the one with news asked to be
visited back, and a folder went unnoticed whenever that second connection failed.
