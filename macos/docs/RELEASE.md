# BatteryHarbor 发布流程

> 这是正式发布（GitHub Release + 应用内更新）的单一事实来源。  
> 发布候选的本地验证见 [RELEASE-CANDIDATE.md](RELEASE-CANDIDATE.md)；本文覆盖真正推送和发版的步骤。  
> 当前正式包使用 `BatteryHarbor Self-Signed` 自签名、未公证；签名身份必须保持不变，否则输入监控授权会丢失。

## 0. 版本规则

| 字段 | 示例 | 规则 |
| --- | --- | --- |
| `CFBundleShortVersionString` | `0.9.3` | 三段数字，面向用户 |
| `CFBundleVersion` | `31` | 正整数，每次发布递增；更新检查以它为准 |
| Git tag | `v0.9.3-preview` | preview 带 `-preview` 后缀；stable 不带 |
| Homebrew `version` | `0.9.3-preview` | 与 tag 去掉前导 `v` 完全一致 |
| 更新通道 | `preview` / `stable` | 当前预览版只更新 `preview`；stable 只在正式稳定版时改 |

每次发布前先确定 `version` 和 `build`，然后所有文件都使用同一个值。**不要复用旧 build，也不要让 tag、Info.plist、manifest、cask 不一致。**

## 1. 预检

在仓库根目录执行：

```sh
git switch main
git pull --ff-only
git status --porcelain          # 必须为空
swift test                      # 必须通过
security find-identity -v -p codesigning | grep "BatteryHarbor Self-Signed"
```

若工作区有未提交内容，先明确处理；不要带脏工作区发版。

## 2. 更新版本号

把下面文件的默认值/文案一起改为本次版本：

- `package-swift.sh`：`BATTERYHARBOR_VERSION` 默认值、`BATTERYHARBOR_BUILD` 默认值
- `Sources/BatteryHarbor/main.swift`：`appVersion` fallback
- `Sources/BatteryHarbor/MainWindow.swift`：`harborAppVersion` fallback
- `Sources/BatteryHarbor/UpdateStore.swift`：两处 `currentVersion` fallback
- `README.md` / `README.en.md`：顶部 preview 行、安装段当前 DMG 文件名

```sh
VERSION=0.9.3
BUILD=31
```

## 3. 构建 universal、自签名 App

```sh
BATTERYHARBOR_VERSION="$VERSION" \
BATTERYHARBOR_BUILD="$BUILD" \
ARCHS="arm64 x86_64" \
CODE_SIGN_IDENTITY="BatteryHarbor Self-Signed" \
./build.sh
```

验证：

```sh
build.noindex/BatteryHarbor.app/Contents/MacOS/BatteryHarbor --version
/usr/libexec/PlistBuddy -c 'Print :CFBundleVersion' build.noindex/BatteryHarbor.app/Contents/Info.plist
lipo -archs build.noindex/BatteryHarbor.app/Contents/MacOS/BatteryHarbor   # arm64 x86_64
codesign --verify --strict --verbose=2 build.noindex/BatteryHarbor.app
codesign -d -r- build.noindex/BatteryHarbor.app                             # certificate leaf 必须是固定自签名证书
```

## 4. 生成发布资产

### 4.1 更新用 ZIP

```sh
mkdir -p "release/publish-$VERSION-preview"
scripts/make_update_zip.sh build.noindex/BatteryHarbor.app \
  "release/publish-$VERSION-preview/BatteryHarbor-$VERSION-preview.zip"
```

记下脚本输出的 SHA-256 和 ZIP 字节数，下一步要用。

### 4.2 人用 DMG

优先用发布候选脚本：

```sh
BATTERYHARBOR_VERSION="$VERSION" BATTERYHARBOR_BUILD="$BUILD" \
RELEASE=1 RELEASE_SIGN_IDENTITY="BatteryHarbor Self-Signed" \
./package-swift.sh release
```

若当前环境不允许 `hdiutil attach`（某些沙箱/CI 会报“权限被拒绝”），用下面的等价手动流程；它不是替代校验，只是绕过本机挂载验证：

```sh
staging=$(mktemp -d /tmp/batteryharbor-dmg.XXXXXX)
ditto --noextattr --norsrc build.noindex/BatteryHarbor.app "$staging/BatteryHarbor.app"
ln -s /Applications "$staging/Applications"
hdiutil create -volname "BatteryHarbor $VERSION Preview" -srcfolder "$staging" \
  -fs HFS+ -format UDZO -ov "release/publish-$VERSION-preview/BatteryHarbor-$VERSION-preview.dmg"
hdiutil verify "release/publish-$VERSION-preview/BatteryHarbor-$VERSION-preview.dmg"
rm -rf "$staging"
```

把 DMG 和 ZIP 都放进发布目录，并生成校验清单：

```sh
cd "release/publish-$VERSION-preview"
shasum -a 256 "BatteryHarbor-$VERSION-preview.dmg" "BatteryHarbor-$VERSION-preview.zip" > SHA256SUMS
```

## 5. 更新签名清单（最容易漏的一步）

`updates/preview.json` 必须指向本次 **ZIP**（不是 DMG），并带上正确的 `version`、`build`、`size`、`sha256`；`updates/preview.json.sig` 必须用固定 Ed25519 私钥重新生成。

推荐用脚本，避免手工抄错：

```sh
python3 scripts/update_update_manifest.py \
  --channel preview \
  --version "$VERSION" \
  --build "$BUILD" \
  --zip "release/publish-$VERSION-preview/BatteryHarbor-$VERSION-preview.zip" \
  --tag "v$VERSION-preview" \
  --notes-title "本次更新标题" \
  --note "第一条亮点" --note "第二条亮点" \
  --private-key "/secure/path/preview.ed25519"
```

确认：

```sh
shasum -a 256 "release/publish-$VERSION-preview/BatteryHarbor-$VERSION-preview.zip"
python3 - <<'PY'
import json
m=json.load(open("updates/preview.json"))
print(m["version"], m["build"], m["download"]["size"], m["download"]["sha256"])
PY
```

私钥**绝不能提交**到仓库；仓库只提交公钥（`UpdateConfiguration.publicKeyBase64`）和 `.sig` 文件。

## 6. 更新 Homebrew cask

```sh
DMG_SHA=$(shasum -a 256 "release/publish-$VERSION-preview/BatteryHarbor-$VERSION-preview.dmg" | awk '{print $1}')
# 手动编辑 Casks/batteryharbor.rb：
#   version "<VERSION>-preview"
#   sha256 "<DMG_SHA>"
```

确认 `Casks/batteryharbor.rb` 的 `version` 与 tag 去掉 `v` 后一致，DMG 地址为：

```text
https://github.com/caigg188/batteryharbor/releases/download/v<version>/BatteryHarbor-<version>.dmg
```

## 7. 写发布说明

在 `release/publish-$VERSION-preview/RELEASE-NOTES.md` 写本版说明，至少包含：

- 版本号 + build；
- 新增/修复；
- 安装步骤（DMG 拖入 Applications，Gatekeeper 处理方式）；
- 签名与授权说明；
- 校验命令；
- 已知限制；
- 如果是第一个带自动更新的版本，明确说明：更早版本仍需手动安装本次 DMG。

## 8. 提交、推送、发布 GitHub Release

```sh
git add Casks/batteryharbor.rb README.md README.en.md package-swift.sh \
  Sources/BatteryHarbor/main.swift Sources/BatteryHarbor/MainWindow.swift \
  Sources/BatteryHarbor/UpdateStore.swift updates/preview.json updates/preview.json.sig
git commit -m "release: prepare $VERSION preview"
git push origin main

gh release create "v$VERSION-preview" \
  "release/publish-$VERSION-preview/BatteryHarbor-$VERSION-preview.dmg" \
  "release/publish-$VERSION-preview/BatteryHarbor-$VERSION-preview.zip" \
  "release/publish-$VERSION-preview/SHA256SUMS" \
  --target main \
  --title "$VERSION preview" \
  --notes-file "release/publish-$VERSION-preview/RELEASE-NOTES.md" \
  --latest
```

发布后在 GitHub Release 页面检查三个资产都存在，且 tag 指向本次 release commit。

## 9. 发布后验证

```sh
# 1) 清单能从 main 读到
curl -fsSL https://raw.githubusercontent.com/caigg188/batteryharbor/main/updates/preview.json

# 2) 下载 ZIP 后 SHA-256 与清单一致
curl -L -o /tmp/BatteryHarbor.zip \
  "https://github.com/caigg188/batteryharbor/releases/download/v$VERSION-preview/BatteryHarbor-$VERSION-preview.zip"
shasum -a 256 /tmp/BatteryHarbor.zip

# 3) DMG 的 Homebrew 校验和与 cask 一致
shasum -a 256 "release/publish-$VERSION-preview/BatteryHarbor-$VERSION-preview.dmg"

# 4) 旧版 → 新版真机演练（至少一次）
#    0.9.2 用户打开应用 → 检查 → 下载 → 安装 → 重启 → 确认输入监控仍在
```

## 10. 本机安装（维护者自用）

```sh
osascript -e 'tell application "BatteryHarbor" to quit' || true
mv /Applications/BatteryHarbor.app \
  "$HOME/Library/Application Support/BatteryHarbor/Backups/BatteryHarbor-OLD-$(date +%Y%m%d-%H%M%S).app"
ditto --noextattr --norsrc build.noindex/BatteryHarbor.app /Applications/BatteryHarbor.app
xattr -dr com.apple.quarantine /Applications/BatteryHarbor.app
open /Applications/BatteryHarbor.app
/Applications/BatteryHarbor.app/Contents/MacOS/BatteryHarbor --diagnose-permissions
```

## 11. 每次发版必须检查的文件

| 文件 | 必须更新 |
| --- | --- |
| `updates/preview.json` | `version`, `build`, `download.url`, `download.size`, `download.sha256`, `publishedAt` |
| `updates/preview.json.sig` | 必须由 `scripts/sign_update_manifest.swift` 重新生成 |
| `Casks/batteryharbor.rb` | `version`, `sha256` |
| `README.md` / `README.en.md` | 顶部版本、当前 DMG 文件名 |
| `package-swift.sh` / 源码 fallback | 版本与 build 默认值 |
| `release/publish-<version>-preview/` | DMG、ZIP、SHA256SUMS、RELEASE-NOTES.md |

## 12. 通道规则

- 当前预览版只从 `updates/preview.json` 更新；不要为了发 preview 去改 `updates/stable.json`。
- 只有发布 stable 正式版时才更新 `updates/stable.json`，并保持 stable 的 build 单调递增。
- 不要删除或复用旧 tag；旧版本通过旧 tag 的资产回滚。
