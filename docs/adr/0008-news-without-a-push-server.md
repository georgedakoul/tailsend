# A closed phone looks for news itself, and nobody pushes

Superseded in part by ADR 0009: friends now wake a phone through Google. The job remains for phones without
Google services and for folders that close soon.

People expect a notification when a friend sends them something. The usual way is Firebase: a server of
ours tells Google's, which wakes the phone. It arrives within seconds, but both would learn who sends
something to whom and when, and the privacy policy says that nobody does.

So Android starts a job (`NewsJob`) about every 15 minutes, the shortest it allows. It asks each friend's
device what it offers and ends. The phone is not reachable meanwhile, so a friend request waits until the
app is opened. The site only sees reads of encrypted records.

Notifications are few on purpose. One when a friend offers something, one before a folder closes: a day
ahead, or a quarter of its time if it is open for less than four days, never less than an hour. Not for a
folder that was saved or declined, not twice, and not while the app is in front. Each kind has a switch.
Android is asked for permission when someone adds or accepts a friend or opens a share, not at the start.

If waiting 15 minutes turns out to matter more than this, Firebase can be added as a choice of the person.
