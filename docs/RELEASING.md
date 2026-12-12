# 发布流程

所有构建都在 GitHub Actions 上完成，本地不产出发布制品。

## 渠道

| 渠道 | 触发 | 产物 | 说明 |
| --- | --- | --- | --- |
| `dev builds (rolling)` | push `main` | `suba-dev-windows-x64.zip` | 预发布 tag `dev`，每次覆盖；适合自用与尝鲜 |
| `v*.*.*` | push tag | `suba-<tag>-windows-x64.zip` + `.sha256` | 正式 Release |

两个 zip 都包含：

```
suba.exe
suba-ui.exe
recipes/            # 内置市场示例
README.md
LICENSE
CHANGELOG.md
THIRD_PARTY_NOTICES.md
```

## 发布前检查

1. `ci` 绿：check + clippy + test。
2. `smoke` 绿（手动触发）：本地 fixture 上的 RSS、recipe 市场、OPML 往返、已读状态。
3. `snapshot` 的截图与当前 UI 一致（如果改了布局/配色）。
4. `CHANGELOG.md` 有对应版本条目。
5. 版本号与 tag 一致（`Cargo.toml` workspace version）。

## 发版

```bash
# 1. 改版本 + changelog
# 2. 提交并推 main，等待 ci / release-dev 绿
git add -A && git commit -m "release: v0.2.1" && git push

# 3. 打 tag（会触发 release-tag）
git tag -a v0.2.1 -m "v0.2.1"
git push origin v0.2.1
```

## 验证制品

```powershell
gh release download v0.2.1 -R juncaifeng/suba -p "*.zip*" -D dist
Get-FileHash dist/suba-v0.2.1-windows-x64.zip -Algorithm SHA256
Get-Content dist/suba-v0.2.1-windows-x64.zip.sha256
```

两者应一致。

正式版还带有 GitHub 的构建来源证明（provenance）：

```bash
gh attestation verify suba-v0.3.4-windows-x64.zip --repo juncaifeng/suba
```

## 回滚

- 预发布：重新跑 `release-dev`，或用 `gh release upload dev <old-zip> --clobber`。
- 正式版：不要移动已发布的 tag；发一个补丁版本（例如 `v0.2.2`）并说明原因。

## 已知限制

- 仅 Windows x64 制品；macOS/Linux 需要加 matrix。
- 未签名，SmartScreen 会提示。
- 真实站点冒烟受 CI 出口限制，发布前建议在本地网络手工跑一遍 `suba add`。
