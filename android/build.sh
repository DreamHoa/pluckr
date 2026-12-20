#!/usr/bin/env bash
# 构建安卓 App 的 release 包，并复制到 src-tauri/phone/pluckr.apk（这个文件进 git，Windows 安装包带上它，电脑端 GET /app 提供下载）。
# 用法：ANDROID_HOME=<Android SDK 的路径> [PLUCKR_ANDROID_SIGNING=<签名配置文件>] android/build.sh（任何目录都行）。
# 没设 PLUCKR_ANDROID_SIGNING 时用调试签名（见 app/build.gradle.kts），这样的包不能覆盖安装正式签名的 Pluckr，要先卸载。
set -euo pipefail
cd "$(dirname "$0")"
export ANDROID_HOME="${ANDROID_HOME:-${ANDROID_SDK_ROOT:?请先设置 ANDROID_HOME（Android SDK 的路径）}}"
if [ -z "${PLUCKR_ANDROID_SIGNING:-}" ]; then
  echo "提醒：没设 PLUCKR_ANDROID_SIGNING，用调试签名构建" >&2
fi
./gradlew assembleRelease --no-daemon
mkdir -p ../src-tauri/phone
cp app/build/outputs/apk/release/app-release.apk ../src-tauri/phone/pluckr.apk
ls -l ../src-tauri/phone/pluckr.apk
