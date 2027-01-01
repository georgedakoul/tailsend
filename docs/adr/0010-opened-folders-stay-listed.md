# A folder opened with a link stays listed until it is stopped

Someone scanned a QR code, looked at the folder, closed the app to do something else, and had nothing left to
return to. The app, or the browser, now keeps the link with the folder's name, picture, size and sender, and
lists it under "Shared with you" beside the folders of friends.

It has to leave the list when the sender stops sharing, and stay while the sender's computer is merely off. The
missing record could not tell the two apart: it was deleted on stopping, and it also expires after two days
without the sender. So stopping now replaces the record with a mark for 30 days. The mark holds no address, only
the hash that already proved who owns the record, and the site answers 410 for it. An older sender needs no
update, because its "delete" has the same effect.

The app asks when the list is shown, every five minutes while it stays on show, and when a folder cannot be
reached. It also drops a folder whose time is up, and one whose record has been missing for 30 days. If the
sender opens an expired share again, friends are asked again, and others need the link once more.
