# macOS 发布候选

发布候选用于核对构建和打包，不是正式分发包，也不替代已在 [GitHub Releases](https://github.com/caigg188/batteryharbor/releases) 发布的旧预览版。

## GitHub Actions

[macOS Release Candidate](<../.github/workflows/release-candidate.yml>) 只接受手动运行，且打包 job 只在 `main` 分支执行。它和 [macOS CI](<../.github/workflows/macos-ci.yml>) 都使用 `macos-26`（Apple Silicon，`arm64`）和 Xcode 26.0.1。应用声明最低运行系统为 macOS 14；源码构建需要 Xcode 26+（macOS 26 SDK 或更新）及其支持的 macOS。CI 检查部署目标，**不证明应用能在 macOS 14 等旧系统上运行，也未验证 Intel**。

工作流先执行默认 Swift 测试和无需挂载磁盘镜像的候选测试，通过后才打包，把候选输出放在 `$RUNNER_TEMP/batteryharbor-candidates`。重新核对校验和后，只将 DMG 和 `SHA256SUMS` 保存为 Actions artifact。可在成功运行的 **Artifacts** 下找到 `BatteryHarbor-macos-arm64-candidate-<commit SHA>-attempt<次序>`，工作流设置保留 14 天。该工作流仅有 `contents: read` 仓库权限，不使用发布 secrets，不会创建 Git tag 或 GitHub Release。

## 本地打包

从仓库根目录运行，把 `/absolute/output` 换成你的绝对输出路径：

```sh
CODE_SIGN_IDENTITY=- RELEASE=1 RELEASE_OUTPUT_DIR=/absolute/output ./package-swift.sh release
```

- 不设置 `RELEASE_OUTPUT_DIR` 时，最终输出默认为仓库下的 `release`。
- 临时 staging 默认使用 `release.noindex`，每次使用独立的构建及挂载目录。临时磁盘镜像放在 `$TMPDIR`，也可用 `RELEASE_IMAGE_TMPDIR` 显式指定；两者都不改变最终输出位置。受限沙箱若无法创建或挂载镜像，可改用 Actions 运行候选流程。
- `RELEASE=1` 只允许 ad hoc（临时）签名，不读取钥匙串或 Apple 凭据，不公证、不打 tag、不创建 Release。

校验前不会出现最终候选目录。验证成功后在输出目录原子新增：

```text
BatteryHarbor-<version>-build<bundle build>-macos-<arch>-candidate/
├── BatteryHarbor-<version>-build<bundle build>-macos-<arch>-candidate.dmg
└── SHA256SUMS
```

`<bundle build>` 对应 `CFBundleVersion`。同名目录不会被覆盖，已有 `release` 下的旧 DMG 保持不变。若卸载失败或打包进程被强制终止，可能留下本次临时挂载；不要按卷名猜设备。只在能用 `hdiutil info` 将镜像路径与本次挂载确认对应时手动卸载，不要删除仍挂载的目录。

## 验证

进入本地候选目录，或进入解压后的 Actions artifact 目录，确认 DMG 与校验清单放在一起，再运行：

```sh
shasum -a 256 -c SHA256SUMS
```

校验的是候选 DMG 的字节是否与清单一致，不代表 Developer ID 签名、公证或运行兼容性。普通 CI 使用与候选打包相同的 App 验证器，核对版本、资源、临时签名及每个 Mach-O 切片的 macOS 14 部署目标。在仓库根目录可复验已构建并临时签名的 App，也可单独演练失败路径而不挂载磁盘镜像：

```sh
python3 scripts/release_candidate.py verify-app build.noindex/BatteryHarbor.app --require-ad-hoc
PYTHONDONTWRITEBYTECODE=1 python3 -m unittest discover -s tests/release -v
```

## 正式分发另行审批

正式分发须单独审批：使用 Developer ID Application 签名并启用 Hardened Runtime，完成公证与装订（staple），按最终文件字节重新生成校验和，再执行正式发布。不得把临时签名的候选 DMG 或其校验清单直接用于正式分发。
