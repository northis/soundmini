# Android and Kotlin Rules

Read [the common rules](../AGENTS.md) first. The client follows
[the plan](../docs/android-client-plan.md): the UI is ready, the signed release and
the update are not.

Build with JDK 17 and the Android SDK (`JAVA_HOME`, `ANDROID_HOME`). Run this in
`android/` before you report a change as done:

```shell
./gradlew lintDebug testDebugUnitTest assembleDebug assembleRelease
```

Start a playlist in a debug build without taps. The service is exported only there:

```shell
adb shell am start-foreground-service -n io.github.northis.soundmini.debug/io.github.northis.soundmini.player.PlaybackService -a play --el playlist 2
adb shell cmd media_session dispatch pause
```

Read the log of a debug build from a connected phone:

```shell
adb shell "run-as io.github.northis.soundmini.debug sh -c 'cat no_backup/logs/*'"
```

The main goal is a small APK built on platform APIs. The rules below take
priority over the external guides:

1. [Android Kotlin Style Guide](https://developer.android.com/kotlin/style-guide)
2. [Kotlin Coding Conventions](https://kotlinlang.org/docs/coding-conventions.html)
3. [Android architecture recommendations](https://developer.android.com/topic/architecture/recommendations),
   where they do not need an extra library

## Agreed Technology

| Task | Use | Do not add without approval |
| --- | --- | --- |
| UI | Android Views | Jetpack Compose, Material Components |
| Audio | `MediaPlayer` | Media3 |
| Network | `HttpURLConnection` | OkHttp, Retrofit |
| JSON | `org.json` | Moshi, Gson |
| Images | `BitmapFactory`, `LruCache` | Glide, Coil |
| Dependencies | Constructor parameters | Hilt, Koin |

Consider Media3 only if `MediaPlayer` cannot meet a confirmed requirement, for
example for caching or gapless playback.

## APK Size

- Enable R8 and resource shrinking for release builds.
- Before you add a library, compare the release APK size with and without it.
  Record the difference in the change description.
- Prefer vector drawables. Do not add native libraries without approval.
- Add an APK size report to CI together with the first release build.

## Files and Code

- Put one main class in one file with the same name. Keep small, closely related
  declarations together, for example a sealed type and its cases.
- Group packages by feature: `player`, `library`, `login`, `settings`.
- Above 300 lines, look for a split by responsibility. CI does not enforce this.
- Keep `Activity`, `Service` and `View` classes thin. Put decisions in plain
  Kotlin classes without Android imports.
- Prefer `val`, immutable data and `internal` or `private` visibility.
- Do not use `!!`. Handle `null` or fail with a clear message.
- Put user-visible text in string resources.

## Threads and Lifecycle

- Do not use the network or the disk on the main thread.
- Give background work an owner and cancel it when the owner stops. Do not use
  `GlobalScope`.
- Do not keep an `Activity` or a `View` in a singleton.

## Playback

- Play audio in a foreground service of type `mediaPlayback` with the platform
  `MediaSession` and a media notification.
- Handle audio focus, disconnected headphones, network loss and a screen that is off.
- Release `MediaPlayer` and `MediaSession` when playback ends for good.
- Save the current track and position so that playback survives a process restart.

## Server and Login

- Follow the API contract in [the common rules](../AGENTS.md#api-contract).
- Use the login scheme from [the Windows player specification](../docs/desktop-client-spec.md):
  open `/api/app-login` in the system browser and receive `soundmini://callback`.
- Treat callback data as untrusted input.
- Encrypt the token with a key from Android Keystore. Exclude it from backups.
- Never send the token over HTTP. Allow HTTP only for local servers, as the
  Windows player does.

## Tests

- Cover API parsing, sorting, queue logic and playback state with local JVM tests.
- Use device tests only for Android behavior: the service, media session, focus
  and login callback.
- Use the same API examples as the server tests, so that both sides check one contract.

## Android Versions

`minSdk` is 29 (Android 10). Do not add code for older versions.
