import com.android.build.api.variant.HostTestBuilder

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.compose)
    alias(libs.plugins.kotlin.serialization)
}

android {
    compileSdk { version = release(37) { minorApiLevel = 2 } }

    namespace = "org.blanche.browser"

    // The installer provides the DNS executable in ApplicationInfo.nativeLibraryDir.
    packaging.jniLibs.useLegacyPackaging = true

    defaultConfig {
        applicationId = "org.blanche.browser"
        minSdk = libs.versions.android.sdk.min.get().toInt()
        targetSdk = 34
        versionCode = androidVersionCode(providers.environmentVariable("BLANCHE_ANDROID_VERSION_CODE").orNull)
        versionName = "0.9.0"
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_11
        targetCompatibility = JavaVersion.VERSION_11
    }

    System.getenv("APK_SIGNING_KEY_STORE_PATH")?.takeIf { it.isNotBlank() }?.let { storeFilePath ->
        signingConfigs {
            register("release") {
                storeFile = file(storeFilePath)
                storePassword = System.getenv("APK_SIGNING_KEY_STORE_PASS")!!
                keyAlias = System.getenv("APK_SIGNING_KEY_ALIAS")!!
                keyPassword = System.getenv("APK_SIGNING_KEY_PASS")!!
            }
        }
    }

    buildTypes {
        debug {}

        release {
            // Local release packages can be signed offline before distribution.
            signingConfig = signingConfigs.findByName("release")
            isMinifyEnabled = false
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"))
        }

        // Custom build types

        val debug = getByName("debug")
        val release = getByName("release")

        register("armv7Debug") {
            initWith(debug)
            ndk { abiFilters.add(getNDKAbi("armv7")) }
        }
        register("armv7Release") {
            initWith(release)
            ndk { abiFilters.add(getNDKAbi("armv7")) }
        }
        register("arm64Debug") {
            initWith(debug)
            ndk { abiFilters.add(getNDKAbi("arm64")) }
        }
        register("arm64Release") {
            initWith(release)
            ndk { abiFilters.add(getNDKAbi("arm64")) }
        }
        register("x86Debug") {
            initWith(debug)
            ndk { abiFilters.add(getNDKAbi("x86")) }
        }
        register("x86Release") {
            initWith(release)
            ndk { abiFilters.add(getNDKAbi("x86")) }
        }
        register("x64Debug") {
            initWith(debug)
            ndk { abiFilters.add(getNDKAbi("x64")) }
        }
        register("x64Release") {
            initWith(release)
            ndk { abiFilters.add(getNDKAbi("x64")) }
        }
    }
}

// Ignore default "debug" and "release" build types
androidComponents {
    // These JVM tests exercise shared app code. Run them once on an enabled variant.
    beforeVariants(selector().withBuildType("arm64Debug")) {
        it.hostTests.getValue(HostTestBuilder.UNIT_TEST_TYPE).enable = true
    }
    beforeVariants {
        if (it.buildType == "release" || it.buildType == "debug") {
            it.enable = false
        }
    }
}

dependencies {
    testImplementation(libs.junit)
    implementation(project(":servoview"))
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.material3.compose)
    implementation(libs.androidx.material3.compose.adaptive)
    implementation(libs.androidx.preference)
    implementation(libs.kotlinx.serialization.json)
}
