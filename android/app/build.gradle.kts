import java.util.Properties

plugins {
    id("com.android.application")
}

android {
    namespace = "io.github.dreamhoa.pluckr.phone"
    compileSdk = 37

    defaultConfig {
        applicationId = "io.github.dreamhoa.pluckr.phone"
        minSdk = 29
        targetSdk = 37
        versionCode = 3
        versionName = "1.0.0"
    }

    // 正式签名：环境变量 PLUCKR_ANDROID_SIGNING 指向一个 properties 文件（storeFile、storePassword、keyAlias、keyPassword），
    // 密钥放在仓库外。没设时 release 包退回调试签名，方便自己从源码构建；调试签名的包不能覆盖安装正式签名的包，要先卸载
    val signingFile = System.getenv("PLUCKR_ANDROID_SIGNING")?.takeIf { it.isNotBlank() }?.let { file(it) }
    signingConfigs {
        if (signingFile != null) {
            require(signingFile.isFile) { "PLUCKR_ANDROID_SIGNING 指向的文件不存在：$signingFile" }
            val p = Properties().apply { signingFile.inputStream().use { load(it) } }
            create("release") {
                storeFile = file(p.getProperty("storeFile"))
                storePassword = p.getProperty("storePassword")
                keyAlias = p.getProperty("keyAlias")
                keyPassword = p.getProperty("keyPassword")
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            signingConfig = signingConfigs.findByName("release") ?: signingConfigs.getByName("debug")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    // Kotlin 标准库带的 .kotlin_builtins 只给反射用，本 App 不用反射：不打进 APK（约 13 KB）
    packaging {
        resources {
            excludes += "kotlin/**/*.kotlin_builtins"
            excludes += "kotlin/*.kotlin_builtins"
        }
    }

    // 调了比 minSdk 新的系统接口又没判断版本：在旧系统上直接闪退（例如 setForegroundServiceBehavior 曾让安卓 10、11 一收发就闪退）。
    // release 构建本来就跑 lintVital，把这一项升成致命，构建时就拦下
    lint {
        fatal += "NewApi"
    }
}

dependencies {
    // 只给 JVM 单元测试用，不进 APK。org.json：单元测试里安卓自带的 org.json 是空桩，要换成真的
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20260814")
}
