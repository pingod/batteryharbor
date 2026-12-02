## 这个 PR 做了什么

<!-- 一两句话。涉及界面请贴图：用 --snapshot-demo 渲染的模拟数据即可，别把真机截图里的设备名带进来。 -->

## 为什么

<!-- 解决的问题；关联 issue 写 Closes #123 -->

## 类型

- [ ] `feat` 新功能
- [ ] `fix` 修 bug
- [ ] `docs` 文档
- [ ] `test` 测试
- [ ] `perf` 性能
- [ ] `chore` 构建 / CI / 杂项

## 验证

<!-- 按改动面勾选，不需要全勾。纯文档改动勾第一项即可。 -->

- [ ] `swift test` 通过
- [ ] `./scripts/device_registry.py --check` 通过（改过 `Devices/`）
- [ ] `./scripts/compat_doc.py --check` 通过（改过设备表或 `docs/COMPATIBILITY.md`）
- [ ] `PYTHONDONTWRITEBYTECODE=1 python3 -m unittest discover -s tests/release` 通过（改过 `scripts/`）
- [ ] 界面改动附 `--snapshot-demo` / `--snapshot-panel-demo` 渲染图
- [ ] 实机验证：<!-- 型号 + 结果；没有实机就写「无实机，仅合成帧测试」 -->

```sh
# 跑过的命令
```

## 如果改动了设备识别或协议

- [ ] 贴了 `--probe explain --record <id>` 或 `--probe decide` 的输出
- [ ] 新记录有 `Verified`：上过真机写 `model:"<型号>"`，只有代码写 `code:<出处>`；能引用测试就加 `test:<测试名>`
- [ ] 同步更新了 [docs/COMPATIBILITY.md](docs/COMPATIBILITY.md) 里对应的行（新增协议族要加一行）
- [ ] 没有把「代码支持」写成「实机已验证」

## 检查项

- [ ] 只做了一件事，没有夹带格式化或无关重排
- [ ] 提交信息符合 Conventional Commits（`feat(protocols):`、`fix(logitech):`、`docs(readme):` …）
- [ ] 没有引入网络请求、遥测、账号系统或后台服务
- [ ] PR 里没有原始帧、全设备日志、序列号或 UUID（实测证据用核对过的单接收器报告）
- [ ] 已阅读 [CONTRIBUTING.md](CONTRIBUTING.md) 与 [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md)
