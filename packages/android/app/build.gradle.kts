plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

// 与 packages/data-manifest/src/dataFiles.ts 的 bundled 角色保持一致。
// Android 不直接引用整个 data 目录，避免 snapshots.db 或运行态文件进 APK。
val requiredDataFiles = listOf(
    "列车时刻表.txt",
    "车次双编号.txt",
    "站台信息.txt",
    "全国火车站列表.txt",
    "火车站经纬度.txt",
    "同城车站.txt",
    "同城换乘时间.txt",
    "假同城车站.txt",
    "普速卧铺规则.txt",
    "手动停靠站.txt",
)
val optionalDataFiles = listOf("数据清单.json")
val dataDirProvider = providers.gradleProperty("dataDir")
val configuredDataDir = dataDirProvider.orNull
val includeRuntimeDb = providers.gradleProperty("includeRuntimeDb")
    .map { it.toBoolean() }
    .orElse(false)

val stageDataAssets = tasks.register<Sync>("stageDataAssets") {
    if (configuredDataDir != null) {
        from(File(configuredDataDir, "base")) {
            requiredDataFiles.forEach { include(it) }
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
        val missing = requiredDataFiles.filterNot { File(base, it).isFile }
        if (missing.isNotEmpty()) {
            throw GradleException(
                "Android assets 缺少数据文件：${missing.joinToString()}（base=$base）。请先用 yizhuan data import 导入数据，或用 -PdataDir 指向完整数据目录。",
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
        versionCode = 1
        versionName = "0.1.0"
    }

    buildTypes {
        release {
            isMinifyEnabled = false
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = "17"
    }

    sourceSets["main"].java.srcDir(layout.buildDirectory.dir("generated/uniffi"))
    sourceSets["main"].assets.srcDir(
        layout.buildDirectory.dir("generated/dataAssets").get().asFile,
    )
}

dependencies {
    implementation("net.java.dev.jna:jna:5.14.0@aar")
}

tasks.matching { it.name == "preBuild" }.configureEach {
    dependsOn(stageDataAssets)
}
