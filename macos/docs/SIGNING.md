# 签名与「输入监控」授权

## 问题

macOS 把「输入监控」的授权记录绑在**代码签名**上。临时签名（ad-hoc）没有身份，系统只能用二进制哈希认人：

```
designated => cdhash H"<每次构建都不一样>"
```

所以每发一版，用户都要重新授权一次。换成证书签名后，系统改用证书认人：

```
designated => identifier "io.github.caigg188.batteryharbor" and certificate leaf = H"<证书指纹>"
```

这条规则里**没有二进制的哈希**，重新编译不会改变它——授权就能跨版本保留。

## 代价与边界

| | 临时签名 | 自签名证书 | Developer ID + 公证 |
| --- | :---: | :---: | :---: |
| 花钱 | 0 | **0** | $99/年 |
| 首次打开被 Gatekeeper 拦 | 是 | 是 | 否 |
| 升级后要重新授权 | **是** | 否 | 否 |
| 能进 Homebrew 上游 | 否 | 否 | 是 |

自签名**不会**让 macOS 不再警告——那只有公证能做到。它只解决「授权跨版本失效」这一件事，而这正好是当前最烦的那件。

## 一次性：创建自签名证书

### 图形界面（推荐）

1. 打开「钥匙串访问」→ 菜单 **证书助理 → 创建证书…**
2. 名称填 `BatteryHarbor Self-Signed`
3. 身份类型选 **自签名根证书**，证书类型选 **代码签名**
4. **把「有效期」改大**（例如 3650 天）。证书助理默认只给 365 天，到期后签不了新版本，身份也就跟着变了——等于每年要用户重新授权一次
5. 创建后，在「我的证书」里找到它，双击 → 展开「信任」→ 设为 **始终信任**

建好之后确认一下有效期：

```sh
security find-certificate -c "BatteryHarbor Self-Signed" -p | openssl x509 -noout -dates
```

### 命令行

macOS 自带的是 LibreSSL，`openssl req -addext` 不可用，要写成配置文件：

```sh
CN="BatteryHarbor Self-Signed"

cat > bh-cert.cnf <<EOF
[ req ]
distinguished_name = dn
x509_extensions = ext
prompt = no
[ dn ]
CN = $CN
[ ext ]
basicConstraints = critical,CA:false
extendedKeyUsage = critical,codeSigning
keyUsage = critical,digitalSignature
EOF

openssl req -x509 -newkey rsa:2048 -nodes -days 3650 \
  -keyout bh-key.pem -out bh-cert.pem -config bh-cert.cnf

# macOS 的 Security 框架不认新版 OpenSSL 默认的 PKCS#12 加密，必须退回 3DES + SHA1，
# 否则 security import 会报 "MAC verification failed during PKCS12 import"。
openssl pkcs12 -export -inkey bh-key.pem -in bh-cert.pem -out bh.p12 \
  -passout pass:changeit \
  -keypbe PBE-SHA1-3DES -certpbe PBE-SHA1-3DES -macalg sha1

security import bh.p12 -k ~/Library/Keychains/login.keychain-db -P changeit -T /usr/bin/codesign
```

**备份 `bh.p12` 和密码**。证书丢了，签名身份就变了，用户又得重新授权一次。

## 构建

本机构建（`./build.sh` 也会优先用 Apple Development 证书，那个身份同样稳定）：

```sh
CODE_SIGN_IDENTITY="BatteryHarbor Self-Signed" ./build.sh
```

发布候选：

```sh
RELEASE=1 RELEASE_SIGN_IDENTITY="BatteryHarbor Self-Signed" ./package-swift.sh release
```

`RELEASE_SIGN_IDENTITY` 只接受自签名证书：写 `Developer ID Application…` 或 `Apple Development…` 会直接报错——那两类身份必须配公证，而这条路径不公证。CI 仍然用临时签名（`CODE_SIGN_IDENTITY=-`），不受影响。

## 验证

```sh
codesign -d -r- build.noindex/BatteryHarbor.app
# designated => identifier "..." and certificate leaf = H"..."   ← 没有 cdhash 就对了
codesign --verify --strict build.noindex/BatteryHarbor.app
```

打包前也可以单独查一次：

```sh
./scripts/release_candidate.py verify-app build.noindex/BatteryHarbor.app \
  --signing-identity "BatteryHarbor Self-Signed"
```

## 从临时签名迁过来

已经装了临时签名版本的用户，换成证书签名后**需要重新授权一次**（签名身份变了）。这一次之后就不用再管了。发版说明里提一句即可。

## 为什么不直接用 Apple Development 证书

能用的：`./build.sh` 本来就会优先挑它，本机调试的授权也能保留。但它绑在 Apple 账号上、一年到期，换账号或续期都会换指纹。自签名证书可以一次签十年，更适合当发布身份。
