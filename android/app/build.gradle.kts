plugins {
    id("com.android.application")
}

/** A value that CI sets, as for the other programs. */
fun fromBuild(name: String, local: String): String =
    providers.environmentVariable(name).orNull?.ifEmpty { null } ?: local

val version = fromBuild("SOUNDMINI_VERSION", "0.0.1")
val (major, minor, patch) = version.split('.').map(String::toInt)

android {
    namespace = "io.github.northis.soundmini"
    compileSdk = 36

    defaultConfig {
        applicationId = providers.gradleProperty("soundmini.applicationId").get()
        minSdk = 29
        targetSdk = 36
        versionCode = major * 1_000_000 + minor * 1_000 + patch
        versionName = version
        // The fork that builds the app is its home.
        buildConfigField("String", "REPO", "\"${fromBuild("SOUNDMINI_REPO", "northis/soundmini")}\"")
        buildConfigField("String", "COMMIT", "\"${fromBuild("SOUNDMINI_COMMIT", "dev").take(7)}\"")
    }
    buildFeatures {
        buildConfig = true
    }
    buildTypes {
        debug {
            applicationIdSuffix = ".debug"
        }
        release {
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
