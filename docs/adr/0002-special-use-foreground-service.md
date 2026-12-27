# Android hosts from a `specialUse` foreground service

A share must stay open until its owner stops it. Android ends `dataSync` foreground services after
6 hours a day in the background, so the hosting service declares `specialUse`, which has no such
limit. The cost is a written justification if the app is ever submitted to Google Play. The APK is
distributed directly, where no review applies.
