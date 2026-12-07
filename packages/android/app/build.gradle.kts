plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

// 与 packages/data-manifest/src/dataFiles.ts 的 distribution 保持一致。
// Android 不直接引用整个 data 目录，避免 snapshots.db、上游派生数据或运行态
// 文件进 APK。
val publicDataFiles = listOf(
    "车站补充.txt",
    "车站排除.txt",
    "同城车站-公开知识.txt",
    "假同城车站.txt",
    "普速卧铺规则.txt",
    "手动停靠站.txt",
)
// 这些文件没有取得再分发许可，只允许本机冒烟时显式开启，公开构建必须排除。
val sourceRequiredDataFiles = listOf(
    "列车时刻表.txt",
    "车次双编号.txt",
    "站台信息.txt",
    "火车站经纬度.txt",
    "同城车站.txt",
    "同城换乘时间.txt",
)
val optionalDataFiles = listOf("数据清单.json", "车站补充.txt", "车站排除.txt")
val dataDirProvider = providers.gradleProperty("dataDir")
val configuredDataDir = dataDirProvider.orNull
val includeSourceRequiredData = providers.gradleProperty("includeSourceRequiredData")
    .map { it.toBoolean() }
    .orElse(false)
val includeRuntimeDb = providers.gradleProperty("includeRuntimeDb")
    .map { it.toBoolean() }
    .orElse(false)
val appVersionName = providers.environmentVariable("YIZHUAN_VERSION_NAME")
    .orElse("0.1.0")
val appVersionCode = providers.environmentVariable("YIZHUAN_VERSION_CODE")
    .orElse("1")
    .map {
        it.toIntOrNull()?.takeIf { code -> code > 0 }
            ?: throw GradleException("YIZHUAN_VERSION_CODE 必须是正整数：$it")
    }
val targetAbi = providers.gradleProperty("androidAbi").orNull
val releaseKeystore = providers.environmentVariable("YIZHUAN_ANDROID_KEYSTORE").orNull
val releaseStorePassword = providers.environmentVariable("YIZHUAN_ANDROID_STORE_PASSWORD").orNull
val releaseKeyAlias = providers.environmentVariable("YIZHUAN_ANDROID_KEY_ALIAS").orNull
val releaseKeyPassword = providers.environmentVariable("YIZHUAN_ANDROID_KEY_PASSWORD").orNull

val stageDataAssets = tasks.register<Sync>("stageDataAssets") {
    val stagedDataFiles = publicDataFiles +
        (if (includeSourceRequiredData.get()) sourceRequiredDataFiles else emptyList<String>())
    if (configuredDataDir != null) {
        from(File(configuredDataDir, "base")) {
            stagedDataFiles.forEach { include(it) }
            optionalDataFiles.forEach { include(it) }
            if (includeRuntimeDb.get()) {
                include("snapshots.db")
            }
        }
    }
    into(layout.buildDirectory.dir("generated/dataAssets/base"))
    doFirst {
        val dataRoot = configuredDataDir ?: return@doFirst
        val base = File(dataRoot, "base")
        val missing = stagedDataFiles
            .filterNot { it in optionalDataFiles }
            .filterNot { File(base, it).isFile }
        if (missing.isNotEmpty()) {
            throw GradleException(
                "Android assets 缺少数据文件：${missing.joinToString()}（base=$base）。请先用 yizhuan data import 导入数据，或用 -PdataDir 指向数据目录；本机冒烟需要上游派生数据时再加 -PincludeSourceRequiredData=true。",
            )
        }
    }
}

android {
    namespace = "com.yizhuan.mobile"
    compileSdk = 35
    buildToolsVersion = "35.0.1"

    defaultConfig {
        applicationId = "com.yizhuan.mobile"
        minSdk = 24
        targetSdk = 35
        versionCode = appVersionCode.get()
        versionName = appVersionName.get()
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        targetAbi?.let { abi ->
            ndk {
                abiFilters += abi
            }
        }
    }

    signingConfigs {
        if (releaseKeystore != null) {
            create("release") {
                storeFile = file(releaseKeystore)
                storePassword = releaseStorePassword
                    ?: throw GradleException("设置 YIZHUAN_ANDROID_KEYSTORE 时还必须设置 YIZHUAN_ANDROID_STORE_PASSWORD")
                keyAlias = releaseKeyAlias
                    ?: throw GradleException("设置 YIZHUAN_ANDROID_KEYSTORE 时还必须设置 YIZHUAN_ANDROID_KEY_ALIAS")
                keyPassword = releaseKeyPassword
                    ?: throw GradleException("设置 YIZHUAN_ANDROID_KEYSTORE 时还必须设置 YIZHUAN_ANDROID_KEY_PASSWORD")
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            if (releaseKeystore != null) {
                signingConfig = signingConfigs.getByName("release")
            }
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = "17"
    }

    buildFeatures {
        compose = true
    }

    sourceSets["main"].java.srcDir(layout.buildDirectory.dir("generated/uniffi"))
    sourceSets["main"].assets.srcDir(
        layout.buildDirectory.dir("generated/dataAssets").get().asFile,
    )

    packaging {
        jniLibs {
            excludes += listOf(
                "lib/armeabi/**",
                "lib/armeabi-v7a/**",
                "lib/mips/**",
                "lib/mips64/**",
                "lib/x86/**",
            )
        }
    }
}

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2024.10.01")
    implementation(composeBom)
    androidTestImplementation(composeBom)

    implementation("net.java.dev.jna:jna:5.14.0@aar")
    implementation("androidx.activity:activity-compose:1.9.3")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.8.7")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.8.7")
    // 必须与 Cargo.lock 中的 rustls-platform-verifier-android 版本一致。
    implementation("org.rustls:rustls-platform-verifier:0.2.0")

    androidTestImplementation("androidx.compose.ui:ui-test-junit4")
    androidTestImplementation("androidx.test:runner:1.7.0")
    androidTestImplementation("androidx.test.espresso:espresso-core:3.7.0")
    androidTestImplementation("androidx.test.ext:junit:1.3.0")
    debugImplementation("androidx.compose.ui:ui-test-manifest")

    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20240303")
}

tasks.matching { it.name == "preBuild" }.configureEach {
    dependsOn(stageDataAssets)
}
