# Friends wake a phone through Google, and the message says nothing

Fifteen minutes (ADR 0008) turned out to be too long: people expect to hear of a folder at once. Android lets
nothing but Google's service start a closed app, short of a permanent connection with a permanent
notification, which drains the battery and which many makers kill.

ADR 0008 rejected Firebase because it would tell a server who sends what to whom. It does not have to:

- A phone gets a token from Google and gives it to its friends, device to device. Strangers never get it. There
  is no list of tokens or friends on any server.
- The device with news first tries to reach the friend directly. Only if that takes more than 6 seconds does it
  send the token to `/api/wake`. The Worker adds the credentials Google asks for and passes the knock on. It
  stores nothing. For that moment it sees the sender's IP address and the token.
- The message has no content. The phone starts, asks its friends' devices what is new, and shows what it
  hears. If nobody answers within 16 seconds it says that a friend wants to share something, because Google
  slows down apps that are woken without showing anything.
- Removing a friend replaces the token. Turning off notifications about folders deletes it. Nobody without a
  friend has one, and Firebase Analytics is not in the app.

The credentials are a service account that can only send messages (`FCM_ACCOUNT`, a Worker secret, and
"tailsend firebase wake account" in 1Password). `res/values/wake.xml` names the project and is not secret.

## Being visible nearby lasts

The switch now stays on until it is turned off, because two people who both want to be found are rarely both
looking at the app. On Android that needs a foreground service of the type `connectedDevice` with a notification.
The code in the signal changes every hour instead of every 15 minutes: each one is a write to KV, which allows
1000 a day for free. Each new person is suggested once, and at most five a day.
