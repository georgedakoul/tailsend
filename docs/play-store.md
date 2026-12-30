# Google Play

What to enter in Play Console, and why. The images and the video are made on an emulator with a screen of
1080 by 1920, and are not kept in the repo.

## Store listing

**Name:** TailSend

**Short description:** Send files of any size with one link, straight from your phone.

**Full description:**

TailSend sends photos, videos and any other file straight from your phone, with one link and no size limit.

Put files in a folder, give it a name and a picture, and send the link or show its QR code. The other person opens it in a browser, looks through the photos and saves what they want. They need no app and no account.

- Any size. Long videos and whole albums go out in full quality, and nothing is compressed.
- Straight from you. Your files are not uploaded to a server. They leave your phone when someone opens your link, encrypted from end to end.
- You decide how long. Keep a folder open for a day, a month or until you stop it. When you stop it, the link ends.
- It keeps going. Lock the phone, close the app or restart it, and the same link still works.
- It picks up where it stopped. A download that lost its connection continues instead of starting over.
- Friends. Add people with a QR code, a link or over Bluetooth, and offer them folders without a link. Nothing opens before they accept.

No accounts, no ads and no tracking. The code is open source.

Good to know: your phone has to be on and online while others download. When two devices cannot reach each other directly, the encrypted data passes through shared relays that limit speed, so very large files take time.

**AI label:** the icon and the feature graphic, which an AI drew as code. Not the screenshots, which are the app itself.

**Category:** Tools. **Contact:** george_damian@koulouris.dev. **Privacy policy:** https://tailsend.koulouris.dev/privacy

## App content

- **Ads:** no.
- **App access:** everything is available without an account.
- **Target audience:** 16 to 17, and 18 and over. The terms say 16.
- **Content rating:** a tool that lets users exchange content. Users can interact, content is not moderated in
  advance, people can be blocked (Friends, Remove) and reported (Profile, and in every received folder).
- **Data safety:** collects "Device or other IDs": the Firebase installation and its token, for app functionality,
  not shared, encrypted in transit, and the person can choose (they come with the first friend, and go with the
  switch Folders from friends). Everything else is exempt: files, names and photos travel encrypted from end to
  end, and the record behind a short link is encrypted with a key that only the link holds. IP addresses are used
  to deliver and to limit requests, never to find a location. There are no accounts.
- **Foreground service, special use.** What it does: "The user picks files and presses Create link. The app
  then serves those files directly from the phone to the people who open the link, until the user presses
  Stop. There is no server that holds a copy." If it is deferred or interrupted: "The link the user has just
  sent does not open, and downloads in progress stop." Why no other type fits: "Transfers are started by the
  recipient at any time, not by the user, and dataSync is limited to six hours a day. The user starts the
  service, sees a permanent notification and can stop it there." Video: a share being made, a download while
  the app is in the background, and Stop all.

- **Video link:** https://github.com/georgedakoul/tailsend/blob/main/docs/images/background-service.mp4

- **Foreground service, connected device.** What it does: "The user turns on Visible nearby on the Friends page. The
  app then sends and hears Bluetooth signals to find people nearby who turned it on too, and suggests them as
  friends." If deferred or interrupted: "People next to each other do not find each other." The user turns it on,
  sees a permanent notification and can turn it off there. Video:
  https://github.com/georgedakoul/tailsend/blob/main/docs/images/nearby-service.mp4

## Signing

Play App Signing uses our own key, handed over on 30 December 2026 with Google's PEPK tool. Google had made one
of its own when the app was created. With that key,
installed copies could not update, and links would stop opening in the app because `assetlinks.json` names ours.
`scripts/build-android.sh` writes `tailsend.aab`, signed with the same key.

"Automatic protection" is off, because it adds Google's code to the app after we tested it. It is on for new apps.
