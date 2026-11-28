plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

// Repo-root `.env` (gitignored, same file the desktop app reads) as the last fallback.
val dotEnv: Map<String, String> = rootProject.file("../../.env").takeIf { it.isFile }
    ?.readLines()
    ?.mapNotNull { line ->
        line.trim().takeIf { it.isNotEmpty() && !it.startsWith("#") && "=" in it }
            ?.split("=", limit = 2)?.let { (k, v) -> k.trim() to v.trim().trim('"') }
    }
    ?.toMap()
    .orEmpty()

fun readRaw(propName: String, vararg envNames: String): String? =
    providers.gradleProperty(propName).orNull
        ?: envNames.firstNotNullOfOrNull { System.getenv(it) }
        ?: envNames.firstNotNullOfOrNull { dotEnv[it]?.takeIf(String::isNotEmpty) }

fun readOptionalInt(propName: String, vararg envNames: String): Int =
    readRaw(propName, *envNames)?.trim()?.toIntOrNull()?.takeIf { it > 0 } ?: 0

fun readOptionalString(propName: String, vararg envNames: String): String =
    readRaw(propName, *envNames)?.trim().orEmpty()

// Debug defaults to the test DC unless `.env`/env/-P sets MILIGRAM_USE_TEST_DC=false.
val debugUseTestDc = readRaw("MILIGRAM_USE_TEST_DC", "MILIGRAM_USE_TEST_DC")
    ?.trim()?.lowercase()?.let { it in setOf("1", "true", "yes") } ?: true

fun escapeJavaString(value: String): String =
    value.replace("\\", "\\\\").replace("\"", "\\\"").replace("\n", "")

val miligramApiId = readOptionalInt("MILIGRAM_API_ID", "MILIGRAM_API_ID", "API_ID")
val miligramApiHash = escapeJavaString(
    readOptionalString("MILIGRAM_API_HASH", "MILIGRAM_API_HASH", "API_HASH"),
)

android {
    namespace = "org.miligram.app"
    compileSdk = 35
    ndkVersion = "27.1.12297006"

    defaultConfig {
        applicationId = "org.miligram.app"
        minSdk = 26
        targetSdk = 35
        versionCode = 1
        versionName = "0.1.0"

        ndk {
            abiFilters += listOf("arm64-v8a")
        }

        // F-Droid-safe: defaults to 0 / "" when omitted so reproducible builds never fail.
        buildConfigField("int", "MILIGRAM_API_ID", "$miligramApiId")
        buildConfigField("String", "MILIGRAM_API_HASH", "\"$miligramApiHash\"")
    }

    buildTypes {
        debug {
            buildConfigField("boolean", "USE_TEST_DC", "$debugUseTestDc")
        }
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
            )
            buildConfigField("boolean", "USE_TEST_DC", "false")
        }
        // Release code (non-debuggable: no CheckJNI, fully AOT/JIT-optimized ART) signed with the
        // local debug key so it can be installed over the debug APK. `./gradlew installFast`.
        create("fast") {
            initWith(getByName("release"))
            signingConfig = signingConfigs.getByName("debug")
            matchingFallbacks += "release"
        }
    }

    buildFeatures {
        buildConfig = true
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = "17"
    }

    packaging {
        jniLibs {
            useLegacyPackaging = false
        }
    }
}

dependencies {
    implementation("androidx.core:core-ktx:1.13.1")
    implementation("androidx.recyclerview:recyclerview:1.3.2")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.10.2")
    implementation("net.java.dev.jna:jna:5.15.0@aar")
    implementation("org.unifiedpush.android:connector:3.3.6")

    testImplementation("junit:junit:4.13.2")
}
