plugins {
    id("com.android.application")
}

android {
    namespace = "io.github.northis.soundmini"
    compileSdk = 36

    defaultConfig {
        applicationId = providers.gradleProperty("soundmini.applicationId").get()
        minSdk = 29
        targetSdk = 36
        versionCode = 1
        versionName = "0.0.1"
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
