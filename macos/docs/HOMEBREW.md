# 用 Homebrew 安装

cask 定义在 [Casks/batteryharbor.rb](../Casks/batteryharbor.rb)。本仓库本身就是一个可用的 tap，不需要单独开仓库。

## 现在就能装

```sh
brew tap caigg188/batteryharbor https://github.com/caigg188/batteryharbor
brew install --cask batteryharbor
```

第一次打开仍要在 **系统设置 → 隐私与安全性** 点「仍要打开」——当前用自签名证书签名、未公证，Homebrew 不会改变这一点。不想看这个弹窗的话，装的时候加 `--no-quarantine`：

```sh
brew install --cask --no-quarantine batteryharbor
```

（等于安装后手动执行 `xattr -dr com.apple.quarantine /Applications/BatteryHarbor.app`，会跳过系统的恶意软件检查，只对信任的包这么做。）

升级与卸载：

```sh
brew upgrade --cask batteryharbor     # 升级；之后 2.4G 可能读不到电量，见下
brew uninstall --cask batteryharbor   # 只删应用
brew uninstall --zap --cask batteryharbor   # 连偏好和壁纸缓存一起删
```

签名身份现在是固定的，正常升级不会再丢授权。只有从早先那一版临时签名升级过来时，需要重新授权一次：应用里「通用设置 → 权限 → 输入监控 → 重置并重新授权…」。

## 从本地文件安装

没装 tap、或者想装一个自己改过的包：

```sh
brew install --cask ./Casks/batteryharbor.rb
```

## 为什么还没提交到 Homebrew/homebrew-cask

上游对新 cask 的审核要求应用用 Developer ID 签名并公证；自签名或临时签名的包会被 `brew audit` 拒掉。拿到 Developer ID 之后按这个顺序做：

1. 用 Developer ID 签名、公证（notarize）、装订（staple）DMG，见 [RELEASE-CANDIDATE.md](RELEASE-CANDIDATE.md) 与仓库 README 的分发说明；
2. 把 `version` 和 `sha256` 换成这次发布的；
3. 删掉 `caveats` 里关于 Gatekeeper 的那段（公证后不再需要）；
4. 按 [homebrew-cask 的贡献流程](https://docs.brew.sh/Adding-Software-to-Homebrew) 提 PR。

在那之前，tap 是最省事的路径。

## 每次发版要改两行

```ruby
version "0.9.1-preview"   # 与 tag 去掉前缀 v 后一致
sha256 "…"                # shasum -a 256 BatteryHarbor-<version>.dmg
```

改完跑一次 `brew audit --cask --online Casks/batteryharbor.rb`（需要先把仓库 tap 进本机）确认没有格式问题。
