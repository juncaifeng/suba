# 真机验收记录

## 环境

- Windows 桌面（1920×1080，已登录交互会话）
- suba v0.3.6 发布包（v0.3.7 仅移除未生效的 `/` 快捷键）
- `@frontendxlab/opencode-computer-use@0.1.5` + `open-computer-use@0.3.5`
- 数据：临时数据目录 + 本地 fixture（`tests/fixtures/feed.xml`，2 条文章）

## 方法

用计算机使用的 MCP 工具驱动真实窗口（JSON-RPC：initialize → get_app_state → click / press_key → get_app_state）：

- 动作工具要求**同一 MCP 会话**先调用 `get_app_state`，否则报 "No app state is available"。
- 点击 Rune 的文本输入要用 `click_method: "app_post"`；默认的 UIA Invoke 不会触发 Rune 的指针聚焦。
- 窗口被其它窗口遮挡时先 `SetWindowPos(HWND_TOPMOST)`，否则截图是空的/点不到。
- 原生保存对话框的按钮是 `Button` 类的 pane，物理坐标点击有效；UIA InvokePattern 不可用。

## 结果

### 搜索（通过）

- 点击命令栏 Edit → 依次按 `o` `n` `e` → `Return`
- AX 断言：
  - 标题 `搜索：one`
  - 计数 `1 篇`
  - 编辑框 `Value: one`
  - 列表仅剩 `Fixture one`

### 导出 OPML（通过）

- 点击侧栏 `导出 OPML…` → 弹出原生保存对话框（窗口标题 `导出 OPML`）
- 点击 `保存(S)` → 生成 `C:\Users\yangzk\Documents\subscriptions.opml`（247 B）
- 内容为合法 OPML，包含：
  `xmlUrl="http://127.0.0.1:8808/feed.xml"`
- 应用底部提示：`已导出到 C:\Users\yangzk\Documents\subscriptions.opml`

### 拖入 OPML（无头通过，真机自动拖拽未成功）

- 无头交互测试：`ui_tests::dropping_an_opml_file_queues_an_import ... ok`
- 用 Explorer + 物理鼠标模拟拖拽时，OLE 拖拽在自动化下没有启动（未出现导入提示）；需要人工从资源管理器拖一次确认。
- 代码上拖放目标挂在根节点，Rune 的投放路由会沿祖先链查找，列表内投放可命中。

## 发现并修复

1. `/` 聚焦命令栏在真实窗口不生效：
   - `Tx::focus("command")` 作用在外层 group，未命中内层编辑框；
   - `.autofocus()` 只对**新挂载**字段生效，已挂载字段重新请求无效；
   - v0.3.7 移除该快捷键与提示，避免误导（命令栏点击搜索已验证）。
2. Rune 的 TextInput 在 debug assertions 下会触发 `INPUT_PLAIN_CONTENT` 断言：无头 UI 测试改用 `uitest` profile（关闭 debug asserts）。

## 复现步骤

```powershell
# 1. 启动 fixture、API server、UI（临时数据目录）
# 2. 通过 open-computer-use 的 mcp 子命令发送 JSON-RPC
#    get_app_state -> click(element_index=13, click_method=app_post) -> press_key(o/n/e) -> press_key(Return)
# 3. 再次 get_app_state 断言 "搜索：one" / "1 篇"
```
