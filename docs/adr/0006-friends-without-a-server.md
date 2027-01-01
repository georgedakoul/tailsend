# Friends talk directly, and nothing arrives before it is accepted

On a PC, ADR 0007 changes what happens while the app is closed.

Two friends' devices visit each other over Tailcat and compare notes. The site only holds an encrypted
address behind each person's permanent code, as it does for shares, so no server knows who is friends
with whom or what they offer. The price is that a friend whose app is closed hears of a folder when
they open it again. A push notification would need Google, Apple and a server of ours in between.

Until someone accepts, the sender's device sends only a name and a profile photo (for a friend request)
or a count and a size (for a folder), never a folder name, a cover or a link. This is enforced by the sending
side and checked again by the receiving side, so that neither a curious nor a hostile friend can put
content in front of a person who has not asked for it.

The profile photo came with 0.8.2. A name alone did not tell people who was asking. The price is that
anyone who has a person's code can put a picture in front of them, once: whoever is declined is not heard
again. Someone who only looks up a code still gets a name and no photo.

People nearby are found over Bluetooth by a service number that holds a code made for the occasion and
changed every hour (every 15 minutes before 0.8, when people were only visible while they looked on). It is the one form that Android, Windows, macOS and Linux can all send. A
Mac cannot send arbitrary data. Browsers cannot send at all, so an iPhone uses the QR code or the link.
