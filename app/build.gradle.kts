import java.util.regex.Pattern

plugins {
    alias(libs.plugins.android.application)
}

fun String.toVersionCode(): Int {
    val regex = Pattern.compile("""(\d+)\.(\d+)\.(\d+)(?:-dev\.(\d+))?""")
    val matcher = regex.matcher(this)

    if (!matcher.matches()) {
        throw GradleException("Invalid version name format: $this")
    }

    val major = matcher.group(1).toInt()
    val minor = matcher.group(2).toInt()
    val patch = matcher.group(3).toInt()
    val dev = matcher.group(4)?.toInt() ?: 99

    return major * 100_000_000 + minor * 100_000 + patch * 100 + dev
}

android {
    // Same package and component names as Morphe's PotHelper, so that Morphe builds find this app.
    namespace = "app.morphe.pot.helper"

    defaultConfig {
        applicationId = "app.morphe.pot.helper"
        minSdk = 26
        compileSdk = 35
        //noinspection OldTargetApi
        targetSdk = 35
        versionName = version as String
        versionCode = versionName?.toVersionCode()

        ndk {
            abiFilters.addAll(listOf("arm64-v8a", "armeabi-v7a", "x86", "x86_64"))
        }
    }

    packaging {
        jniLibs {
            // Keep the native library stored uncompressed in the APK and map it straight from
            // there: no copy on disk at install time, faster start on low end devices.
            useLegacyPackaging = false
        }
    }

    buildTypes {
        release {
            // R8: smaller DEX and no unused resources. proguard-rules.pro keeps what JNI looks up by name.
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")

            // Debug-signed when no keystore is provided, so the APK installs out of the box.
            val keystoreFile = file("keystore.jks")
            signingConfig = if (keystoreFile.exists()) {
                signingConfigs.create("release") {
                    storeFile = keystoreFile
                    storePassword = System.getenv("KEYSTORE_PASSWORD")
                    keyAlias = System.getenv("KEYSTORE_ENTRY_ALIAS")
                    keyPassword = System.getenv("KEYSTORE_ENTRY_PASSWORD")
                }
            } else {
                signingConfigs.getByName("debug")
            }
        }
    }

    // No dependency metadata blob in the APK signing block (there are no dependencies anyway).
    dependenciesInfo {
        includeInApk = false
        includeInBundle = false
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_21
        targetCompatibility = JavaVersion.VERSION_21
    }
}

// Builds the Rust core for all four ABIs into src/main/jniLibs.
// CI does this in its own step and passes -PskipRust=true.
val cargoNdk = tasks.register<Exec>("cargoNdk") {
    group = "build"
    description = "Builds the Rust core with cargo-ndk"
    onlyIf { !project.hasProperty("skipRust") }
    workingDir = rootProject.file("rust")
    commandLine(
        "cargo", "ndk",
        "-t", "arm64-v8a", "-t", "armeabi-v7a", "-t", "x86", "-t", "x86_64",
        "--platform", "26",
        "-o", file("src/main/jniLibs").absolutePath,
        "build", "--release", "--locked",
    )
}

tasks.named("preBuild") {
    dependsOn(cargoNdk)
}

tasks.whenTaskAdded {
    if (name.startsWith("lintVital")) {
        enabled = false
    }
}
