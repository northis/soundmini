plugins {
    id("com.android.application")
}

/** A value that CI sets, as for the other programs. */
fun fromBuild(name: String, local: String): String =
    providers.environmentVariable(name).orNull?.ifEmpty { null } ?: local

val version = fromBuild("SOUNDMINI_VERSION", "0.0.1")
val (major, minor, patch) = version.split('.').map(String::toInt)

// The fork that builds the app is its home: it has its own updates and its own id.
val repo = fromBuild("SOUNDMINI_REPO", "northis/soundmini")
val owner = repo.substringBefore('/').lowercase().replace('-', '_').replace(Regex("^(?=[0-9])"), "u")
val keystore = fromBuild("ANDROID_KEYSTORE_FILE", "")

android {
    namespace = "io.github.northis.soundmini"
    compileSdk = 36

    defaultConfig {
        applicationId = "io.github.$owner.soundmini"
        minSdk = 29
        targetSdk = 36
        versionCode = major * 1_000_000 + minor * 1_000 + patch
        versionName = version
        buildConfigField("String", "REPO", "\"$repo\"")
        // Another address is for tests of the update only.
        buildConfigField("String", "UPDATE_API", "\"${fromBuild("SOUNDMINI_UPDATE_API", "https://api.github.com")}\"")
        buildConfigField("String", "COMMIT", "\"${fromBuild("SOUNDMINI_COMMIT", "dev").take(7)}\"")
    }
    buildFeatures {
        buildConfig = true
    }
    signingConfigs {
        create("release") {
            if (keystore.isNotEmpty()) {
                storeFile = file(keystore)
                storePassword = fromBuild("ANDROID_KEYSTORE_PASSWORD", "")
                keyAlias = "soundmini"
                keyPassword = storePassword
            }
        }
    }
    buildTypes {
        debug {
            applicationIdSuffix = ".debug"
        }
        release {
            // Without a key it is a build for this computer only.
            signingConfig = signingConfigs.getByName(if (keystore.isEmpty()) "debug" else "release")
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"))
        }
    }
    lint {
        warningsAsErrors = true
        // There is no bundle: the APK has all languages.
        disable += "AppBundleLocaleChanges"
        // The first release targets 36, see docs/android-client-plan.md.
        disable += setOf("OldTargetApi", "GradleDependency", "AndroidGradlePluginVersion")
    }
}

dependencies {
    testImplementation("junit:junit:4.13.2")
    // android.jar has only stubs of org.json for local tests.
    testImplementation("org.json:json:20240303")
}
