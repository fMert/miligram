plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

fun readOptionalInt(propName: String, vararg envNames: String): Int {
    val raw = providers.gradleProperty(propName).orNull
        ?: envNames.firstNotNullOfOrNull { System.getenv(it) }
    return raw?.trim()?.toIntOrNull()?.takeIf { it > 0 } ?: 0
}

fun readOptionalString(propName: String, vararg envNames: String): String {
    val raw = providers.gradleProperty(propName).orNull
        ?: envNames.firstNotNullOfOrNull { System.getenv(it) }
    return raw?.trim().orEmpty()
}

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
            buildConfigField("boolean", "USE_TEST_DC", "true")
        }
        release {
            isMinifyEnabled = false
            buildConfigField("boolean", "USE_TEST_DC", "false")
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
