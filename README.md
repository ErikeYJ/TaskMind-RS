# TaskMind（Rust 重写版）

TaskMind 的纯 Rust 重写工程（egui / eframe），旧版位于 `../TaskMind`（Electron），作为行为参照与数据兼容基线。

## 阶段进度

### M0（工具链与交互技术验证）— 已通过（2026-12-17）

- [x] Rust 1.100.1 + MSVC Build Tools 2022，默认工具链 `stable-x86_64-pc-windows-msvc`
- [x] 中文 IME 输入（人工实测通过）
- [x] 剪贴板图片 Ctrl+V（`Event::PasteImage`）
- [x] 透明置顶浮球（M0 验证版；M4 后已按原版补齐，见下）
- [x] 托盘图标与菜单（打开主界面 / 浮球开关 / 通知 / 退出；关闭主窗口隐藏到托盘）
- [x] Windows 通知（`tauri-winrt-notification`，点击唤起主窗口）

### M1（core crate 领域规则 / SQLite / 服务）— 已完成

- `cargo test -p taskmind-core`：`rules` 45 项、`services` 66 项全部通过。
- 数据目录沿用 `%APPDATA%\TaskMind`（可用 `TASKMIND_DATA_DIR` 覆盖做隔离测试）；安装包与开机自启项使用 `TaskMind-RS` 独立标识，可与原版 TaskMind 并存安装（数据目录仍共享、schema v5 兼容）。

### M2（主界面 MVP）— 已实现并完成自动化交互自测（2026-12-18）

- 五视图（今日待办 / 未完成 / 进行中 / 已完成 / 挂起）与侧栏计数
- 任务卡片：状态操作（开始 / 挂起 / 恢复 / 完成 / 还原）、多选批量操作、删除撤销
- 任务详情侧栏：字段、清单增删勾选、活动记录、编辑 / 删除
- 添加 / 编辑任务：标题、内容、客户、项目、截止日期/时间、重复、备注
- 项目列表与筛选（新建 / 编辑 / 置顶 / 归档 / 删除撤销、未关联项目）
- 全局搜索（Ctrl+K）、快捷键 Ctrl+N 新建、Esc 关闭浮层
- 浮球 Top 3 接入真实任务数据，点击可打开对应任务详情

### M3（截图与 AI 识别）— 已实现并完成自测（2026-12-18）

- 截图输入：Ctrl+V 剪贴板位图（`Event::PasteImage`）、拖拽文件（`dropped_files`）、原生文件选择器（`rfd`，PNG/JPEG/WebP）
- 图片校验与处理：单张 ≤20MB、每任务/对话框 ≤12 张；>3MB 自动按最长边 1920 压缩为 JPEG（q86，仍过大降 q78）；后台线程读取/编码避免卡 UI；预览纹理
- 截图落库：复用 core `MediaService` 保存原图与 ≤480 宽缩略图；添加任务时随任务保存；详情页追加/删除（二次确认并清理磁盘文件）
- 缩略图网格与灯箱：2 列 4:3 缩略图；全屏灯箱缩放 100%–300%（±50%、重置）、上一张/下一张、方向键切换、Esc/背景关闭、原图失败回退缩略图
- 添加任务 AI：多图/多任务提取（后台线程调用 core `ai_service::extract_tasks`）；单任务结果按 `ai_draft` 保留手改字段并支持「覆盖手改字段」；多任务生成可编辑/可移除草稿并批量创建（共享截图）；450ms 防抖重识别、generation 丢弃过期结果
- 失败与无 Key：错误横幅 + 重试；无 Key 提示并正常手动建档；AI 失败仍可手动保存（截图照常入库）
- 无头 UI 测试层（`egui_kittest 0.38.1`，不开窗口、不占用真实鼠标键盘）：覆盖粘贴图片→添加任务→落库、任务状态流转与侧栏导航、详情粘贴/缩略图/灯箱缩放切图/删除截图；另有 AI 草稿合并/覆盖、多任务草稿共享截图、错误态、图片数量与字段校验单测
- 自测记录（2026-12-18）：隔离数据目录实测粘贴、文件选择、大图压缩（8.4MB PNG → 1920×1344 JPEG 3.1MB）、缩略图/灯箱/删除、真实 Key 单任务与多图多任务草稿保存、手改字段保留/覆盖、无效 Key 报错重试与手动兜底；`cargo test -p taskmind-app` 10 项、`taskmind-core` 45+66 项全部通过，`cargo check --workspace` 0 warning

### M4（周边能力）— 已实现并通过无头测试（2026-12-18）

- 任务周边：清单项编辑/上移下移、稍后提醒（10 分钟/1 小时/明天 09:00/清除）、批量移动到项目、重复任务完成自动生成下一期、添加任务项目智能建议（350ms 防抖，客户/标题/内容/备注匹配）
- 周总结：周视图上一周/下一周/回到本周、自定义日期范围、纯文本/Markdown、分组小结可编辑（覆盖持久化到当前会话）、复制与保存文件
- CSV 导出：任务/项目双页、字段勾选、全部/当前视图/当前项目范围、rfd 保存
- 设置弹窗：AI Key 加密保存/清除、模型配置、测试连接（后台线程）、提醒设置与发送测试通知、主题（跟随系统/浅色/深色动态调色板）、浮球显示与重置位置、开机自启（HKCU Run + `--hidden`）、备份设置/立即备份/打开目录/导出/导入暂存、更新检查/打开发布页（自动下载安装见「自动更新与签名说明」）、关于（浮球大小滑杆与导入二次确认见下节补齐）
- 首次引导：欢迎页、功能卡片、可选 AI Key、开机自启、稍后配置/保存并开始
- 运行时：提醒引擎 30 秒轮询 + 系统通知（点击唤起任务/主窗口，含迟到 30 分钟仍提醒的 P1 修复）、每日自动备份、启动时应用 pending import、`--hidden` 隐藏启动、单实例互斥并唤起已有主窗口、窗口尺寸/位置恢复与 1 秒节流保存、托盘菜单与旧版对齐（打开/添加/设置/浮球/开机自启/退出）
- 无头测试：M4 阶段 `cargo test -p taskmind-app` 19 项通过（含首次引导、设置保存/主题切换/备份、周总结切换、CSV、稍后提醒、清单编辑/排序、批量移动、项目建议、启动导入、M3 回归）；当前总数见下节
- 真实桌面边界（系统托盘/浮球窗口/Toast/原生文件对话框/注册表）仍建议按验收清单人工抽验一次

### 浮球与导入确认对齐原版 — 已实现并通过自动化验证（2026-12-18）

- 桌面浮球（`crates/app/src/ball.rs`）：独立透明置顶 viewport；默认 88px；悬停 280ms 展开 / 离开 260ms 收起、点击切换；4px 拖动阈值、15s 安全结束；松手贴边吸附缩小（0.62，最小 44，四边）并恢复大小/居中；多显示器 work area 夹取与越界回夹；位置/大小/停靠持久化（`settings.json` ball 字段沿用旧版）；Win32 原生右键菜单（打开主界面 / 添加任务 / 设置 / 隐藏浮球 / 退出 TaskMind）；Top 3 面板文案、空态、状态点、截止标签与色阶、铃铛/对勾、数量角标、外链按钮与脉冲点按旧版 `BallApp.tsx` 对齐
- 设置页「外观与启动」新增浮球大小卡片：当前 px 文案、渐变预览、56–120px 步进 8 滑杆，保存后写入 `ball.size` 并即时重算窗口位置/贴边尺寸
- 备份导入：选 zip → 校验暂存（失败直接报错并清理）→ 二次确认弹窗（取消 / 确认导入）→ 确认后才写 `pending-import.json` 并提示退出重启生效；取消、Esc、写入失败均清理暂存目录
- 渲染后端：eframe 改用 glow/OpenGL（关闭默认 wgpu）：Windows 上 wgpu 的 HWND surface 为 Opaque，透明浮球会显示白底；glow + root `with_transparent(true)` 实测透明正常
- 前台实机测试（2026-12-18，隔离数据目录 + 真实鼠标键盘）：引导完成、添加带今日截止任务、浮球对勾/铃铛与数量角标、悬停展开 Top 面板、离开收起、点击切换、右键原生菜单（设置/添加任务/隐藏浮球/退出）、拖动贴左吸附 55px 与拖离恢复 88px、点击面板任务行打开详情、设置页滑杆改 104px 保存并重算窗口、重置位置、导入备份取消/非法 zip 清理/确认写 pending-import 并重启恢复（生成 pre-import 回滚备份）、隐藏浮球后从设置重新显示；实测同时修复：边框 1px 顶线残影、点击切换被悬停重展开覆盖、快速拖动按下点滞后（改用 `press_origin`）、主窗口重复启动尺寸增长（保存 `inner_rect` 尺寸，重启保持 1216×839 不变）
- 测试：`cargo test -p taskmind-app` 40 项通过（浮球几何/停靠/悬停计时/拖动（含按下点滞后）/重置/设置同步/菜单映射单测 18 项；无头 UI 覆盖浮球大小滑杆持久化与导入确认取消/确认/Esc/非法 zip 3 项）；`cargo test -p taskmind-core` 45+66 项通过；`cargo check --workspace` 0 warning

### UI 原版复刻（2026-12-18）

- 新增 `crates/app/src/ui_kit.rs`：按旧版 Tailwind 设计令牌复刻视觉基元（lucide 风格矢量图标 34 个、primary/secondary/ghost/soft/danger 按钮、圆角胶囊与计数徽标、软/强阴影、虚线圆角框、文本截断与换行布局）；`theme.rs` 补齐 `border_strong`、`primary_hover`、`primary_fg`、`warning` 等变量并统一控件圆角/描边/字体
- 字体改用系统 Microsoft YaHei UI 常规 + 粗体（`msyh.ttc` / `msyhbd.ttc` 的 TTC 索引 1，而非索引 0 的 Microsoft YaHei）；新增 `bold` 字体族用于原版 `font-semibold` 标题/按钮文字，`font-medium` 按浏览器回退规则映射为常规字重；页头右侧设置图标改为 lucide `settings-2` 双滑杆样式，侧栏底部 AI 提示按原版换行
- 主界面：248px 侧栏（品牌图标+副标题、视图导航图标/计数胶囊/选中投影、项目分组/新建虚线按钮/置顶/编辑/未关联/已归档搜索、AI 提示卡、设置与版本）；头部（22px 标题+计数胶囊+筛选/AI 徽标+图标按钮+主操作）；AI 未配置横幅；1024px 居中主内容；多选工具栏与批量操作条；任务卡片（圆角 16、悬浮阴影上移、左侧状态色条、项目/客户胶囊、状态/截止/截图/清单徽标、状态操作按钮）；视图虚线空态与图标块
- 详情抽屉：全屏遮罩 + 600px 右侧滑出层、徽标行+标题+操作区、信息网格、重复/稍后提醒卡、内容/备注/可勾选清单（上移下移编辑删除）/截图网格（圆角 4:3、悬浮删除）/活动时间线
- 弹窗：添加任务/设置/首次引导/周总结/导出/搜索/确认框统一 16px 圆角、强阴影与粗体标题；截图区空态虚线框与缩略图悬浮删除
- 无头测试同步适配新结构（任务标题按钮打开详情、滚动到截图区、设置按钮多入口去重、批量多选布局稳定），`cargo test -p taskmind-app` 40 项通过

### M6（最终 release 打包）— 已生成并验证（2026-12-18）

- 版本号统一：workspace `package.version = 0.2.0`，core `APP_VERSION = 0.2.0`
- 图标与版本资源：`crates/app/build.rs` 调用 Windows Kits `rc.exe` 将 `resources/icon.ico` 与 VERSIONINFO（FileDescription/CompanyName/FileVersion/ProductVersion/OriginalFilename）编入 exe；主窗口与浮球 viewport 通过 `ViewportBuilder::with_icon` 使用 `resources/icon.png`
- 产物（`release/`）：
  - `TaskMind-0.2.0-x64.exe`：NSIS 3.13 简体中文安装包（LZMA，约 5.4MB；当前用户安装到独立目录 `%LOCALAPPDATA%\Programs\TaskMind-RS`，桌面/开始菜单快捷方式与卸载项均以 `TaskMind-RS` 命名，不覆盖原版 TaskMind 安装；卸载保留 `%APPDATA%\TaskMind` 数据；未签名）
  - `TaskMind-0.2.0-portable.exe`：单文件绿色版（约 18.2MB，与 release exe 相同）
  - `TaskMind-0.2.0-portable.zip`：绿色版压缩包（`TaskMind-0.2.0-portable/TaskMind.exe`，约 7.3MB）
  - `SHA256SUMS.txt`：以上三件产物的 SHA256（`sha256sum -c` 通过）
- 验证：release 便携 exe 以隔离数据目录启动正常、浮球透明渲染正常；NSIS 安装包静默默认安装到 `%LOCALAPPDATA%\Programs\TaskMind-RS`，`TaskMind.exe` 哈希与源 exe 一致、版本信息 0.2.0、`TaskMind-RS` 桌面/开始菜单快捷方式与卸载注册表项齐全，不触碰原版 `TaskMind` 路径；静默卸载后 `TaskMind-RS` 安装目录/快捷方式/卸载注册表项均清理，`%APPDATA%\TaskMind` 数据保留；开机自启 HKCU Run 值独立为 `TaskMind-RS`。安装包脚本在 `packaging/installer.nsi`（需本机/临时提供 NSIS `makensis`；本次使用临时便携版 NSIS 3.13，已清理）
- 待办：GitHub Release `v0.2.0` 上传与 Authenticode 签名（需证书）未执行

### v0.3.0 UI 重设计与品牌 Logo — 已发布（2026-12-22）

- 全新「温润纸感」设计系统：暖米纸画布/纸白表面/松柏绿主色/琥珀强调，明暗两套主题与语义色板；新增自绘下拉选择器、统一输入框/按钮/徽标/滚动条与卡片层级
- 内置开源字体（OFL）：Noto Sans SC Regular/Medium/SemiBold、Noto Serif SC SemiBold、IBM Plex Mono Regular；系统微软雅黑仅作缺字兜底
- 图标全量切换为 Phosphor 图标字体（Regular/Fill），移除手绘图标；重做主界面/侧栏/任务卡片/空状态/详情抽屉/添加任务/设置/周总结/导出/搜索/引导/浮球
- 新品牌 Logo：微信聊天气泡 + 松枝绿完成对勾 + 琥珀提醒点，同步更新桌面应用图标、托盘图标、安装包 ICO 与浮球中心标记
- 回归测试：`cargo test --workspace --all-targets` 151 项全部通过（app 40 + core 111）
- 版本号统一：workspace `package.version = 0.3.0`、core `APP_VERSION = 0.3.0`、安装包 `0.3.0`
- 产物（`release/`）：`TaskMind-0.3.0-x64.exe`、`TaskMind-0.3.0-portable.exe`、`TaskMind-0.3.0-portable.zip`、`SHA256SUMS.txt`

### v0.3.0 图标更换：C 三卡优先（2026-12-22）

- 在 v0.3.0 基础上采用候选 **C 三卡优先** 替换应用图标：`resources/icon.ico`（多尺寸 16–256 ICO）、`resources/icon.png`（256px，窗口与侧栏品牌图标）、`resources/tray.png`（32px，托盘图标）
- 浮球中心品牌标记同步改为「三张叠放任务卡 + 琥珀急件条 + 松枝绿完成勾」（`crates/app/src/ball.rs::draw_brand_mark`），不再使用旧版聊天气泡标记
- 重新打包 `release/`：`TaskMind-0.3.0-x64.exe`（NSIS，11.1MB，SHA256 `58a1a4d5…815da6`）、`TaskMind-0.3.0-portable.exe`（30.4MB，`491a3ba3…0ae029`）、`TaskMind-0.3.0-portable.zip`（14.9MB，`beabe9c9…3e2546`）与 `SHA256SUMS.txt`
- 验证：`cargo test -p taskmind-app` 40 passed、`cargo test -p taskmind-core` 45+66 passed、`cargo check --workspace` 0 warning；隔离数据目录前台启动便携版确认窗口标题栏/任务栏图标、侧栏品牌图标、托盘图标、浮球中心标记均为新图标；NSIS 静默安装到 `%LOCALAPPDATA%\Programs\TaskMind-RS` 后 exe 哈希与便携版一致、版本 0.3.0、快捷方式/卸载项齐全，静默卸载清理干净且 `%APPDATA%\TaskMind` 保留

### v0.3.2 图标与更新检查修复 — 已发布（2026-12-23）

- 逐尺寸原生渲染多尺寸 ICO/PNG（16–256px），小尺寸使用简化单卡图形；窗口/任务栏/托盘图标按系统 DPI 从内嵌 ICO 加载；浮球中心标记简化为清晰单卡版本
- NSIS 覆盖安装时显式重建快捷方式并调用 `SHChangeNotify` 刷新图标缓存（脚本使用 UTF-8 BOM）
- 更新检查改指向 `ErikeYJ/TaskMind-RS`，修复发布页白名单与重复提示
- 回归测试：`cargo test --workspace --all-targets` 155 项全部通过（app 43 + core 111）
- 版本号统一：workspace `package.version = 0.3.2`、core `APP_VERSION = 0.3.2`、安装包 `0.3.2`
- 产物（`release/`）：`TaskMind-0.3.2-x64.exe`、`TaskMind-0.3.2-portable.exe`、`TaskMind-0.3.2-portable.zip`、`SHA256SUMS.txt`

### v0.3.3 旧版闭环补齐与 UI 细节优化 — 已发布（2026-12-23）

- 旧版 issue 闭环：添加/编辑任务内联新建项目、全局搜索 `↑/↓/Enter` 键盘导航与关键词高亮、撤销 Toast 延长至 10 秒与退出清理、项目上移/下移排序、批量删除二次确认、周报分组小结恢复默认、重复任务详情展示并跳转下一次任务、清单全部完成后提示标记完成
- AI 与发布：AI 失败诊断包（错误上下文 + 截图，不含 API Key）、瞬时失败重试测试与 `ai_live` 真实 E2E 测试；新增 `packaging/sign-release.ps1` 签名脚本与发布说明
- UI 优化：编辑任务弹窗与内联新建项目滚动适配；详情时间戳单行显示、挂起任务隐藏空白稍后提醒卡；搜索结果卡满宽与 hover；项目排序边界禁用；图标按钮悬浮提示；紧凑侧栏与长项目名截断；深色主题同步窗口标题栏；浮球大小圆形滑杆与预览标签；次要文字对比度/字号、禁用态与焦点描边打磨
- 回归测试：`cargo test --workspace --all-targets` 176 项全部通过（app 57 + core 119，另 1 项 AI 真实 E2E 默认 ignored）
- 版本号统一：workspace `package.version = 0.3.3`、core `APP_VERSION = 0.3.3`、安装包 `0.3.3`
- 产物（`release/`）：`TaskMind-0.3.3-x64.exe`、`TaskMind-0.3.3-portable.exe`、`TaskMind-0.3.3-portable.zip`、`SHA256SUMS.txt`

### v0.3.4 回归修复与日期时间选择 — 已发布（2026-12-24）

- 新增：添加/编辑任务（含 AI 多任务草稿）日期时间可视化选择器：日历（年月切换、今天高亮、今天/清除/关闭）、时间（常用时间、小时/分钟、清除），保留手动输入
- 修复：`--hidden` 启动主窗口仍显示；开机自启启动时同步注册表并迁移旧版 `com.taskmind.app` Run 项；深色/浅色窗口标题栏通过 DWM 稳定同步
- 修复：CSV“当前项目”作用域残留与字段列顺序；撤销 Toast 错挂；归档项目展示与编辑下拉；详情滚动重置；活动记录本地化与旧 `status` 活动映射；字段长度上限与 AI 截断一致
- 修复：Toast 被模态框遮挡；Ctrl/Shift 多选；下拉展开时 Esc 误关弹窗；详情标签折行；主弹窗遮罩关闭；搜索首尾循环；选择器/下拉长文本截断；AI 错误文本对齐、重复重试与草稿残留；浮球空态面板裁切；周报非法范围重复重建与跨周覆盖串用；备份孤儿暂存清理；单任务/项目删除二次确认
- 回归测试：`cargo test --workspace --all-targets` 189 项全部通过（app 66 + core lib 3 + rules 46 + services 74，另 1 项 AI 真实 E2E 默认 ignored）
- 版本号统一：workspace `package.version = 0.3.4`、core `APP_VERSION = 0.3.4`、安装包 `0.3.4`
- 产物（`release/`）：`TaskMind-0.3.4-x64.exe`、`TaskMind-0.3.4-portable.exe`、`TaskMind-0.3.4-portable.zip`、`SHA256SUMS.txt`

### 自动更新与签名说明

- 设置 → 更新：检查 GitHub 公开 Release（只请求公开版本信息，不发送本机任务或设置数据），显示新版本号、更新说明及「打开发布页」入口。
- 自动下载：发现新版本后可点击「下载并安装更新」。安装版（`%LOCALAPPDATA%\Programs\TaskMind-RS`）下载对应 `TaskMind-<version>-x64.exe` 安装包；绿色便携版下载 `TaskMind-<version>-portable.exe`；下载完成后按 GitHub Release 提供的 SHA256 摘要校验。
- 安装：下载成功后按钮切换为「重启并安装更新」，经用户确认后退出应用；辅助脚本等待进程退出后静默安装（安装版）或替换当前 exe（便携版）并重新启动。更新不会在后台静默安装。
- 失败兜底：下载、校验或安装失败时保留「打开发布页」手动下载入口，不影响应用正常使用与启动。
- 签名：当前发布产物未配置代码签名证书，Windows 可能提示 SmartScreen / 未知发布者；界面会明确提示。发布脚本 `packaging/sign-release.ps1` 已准备好，未配置证书时跳过签名步骤即可。
- 签名脚本：调用 Windows SDK 的 `signtool.exe`，使用 SHA-256 文件摘要与 RFC 3161 时间戳（默认 `http://timestamp.digicert.com`），签名后执行 `signtool verify /pa /v`。证书二选一：
  - 证书存储：`.\packaging\sign-release.ps1 -Thumbprint <SHA1> [-CertStore CurrentUser|LocalMachine] [-CertStoreName My]`
  - PFX 文件：`.\packaging\sign-release.ps1 -PfxPath .\cert.pfx -PfxPassword $env:TASKMIND_SIGN_PFX_PASSWORD`（未传 `-PfxPassword` 时读取 `TASKMIND_SIGN_PFX_PASSWORD`）
  - 默认签名 `target\release\taskmind-app.exe`、`release\TaskMind-<version>-portable.exe`、`release\TaskMind-<version>-x64.exe`；可用 `-AppOnly` / `-ReleaseOnly` / `-Files` 限定范围，`-SkipVerify` 跳过校验，`-SignToolPath` 指定 `signtool.exe`。若本机执行策略阻止脚本运行，可改用 `powershell -ExecutionPolicy Bypass -File packaging\sign-release.ps1 ...`。
- 含签名的发布顺序：`cargo build --release -p taskmind-app` → `.\packaging\sign-release.ps1 -AppOnly`（先签内置 exe）→ 复制/压缩绿色版 → `makensis packaging\installer.nsi`（内嵌已签名 exe）→ `.\packaging\sign-release.ps1 -ReleaseOnly`（签安装包）→ 重新生成 `release\SHA256SUMS.txt`。自动更新下载校验基于 GitHub Release 的 SHA256 摘要，未签名发布不受影响。

### AI 识别诊断与真实 E2E

- 添加任务 AI 识别失败（网络/接口错误、未识别到任务、线程中断）时，会在 `%APPDATA%\TaskMind\diagnostics\ai-error-<时间>-<短ID>\` 保存 `diagnostic.json`（时间、版本、错误码/信息、是否配置 Key、provider/baseUrl/model、截图数量与文件名）及当时提交的截图副本，不包含 API Key；界面错误区展示诊断路径。
- 真实 AI 端到端测试默认忽略，设置环境变量后运行（Git Bash 示例）：

  ```bash
  TASKMIND_AI_KEY=... TASKMIND_AI_E2E_IMAGE=path/to/screenshot.png \
    cargo test -p taskmind-core --test ai_live -- --ignored --nocapture
  ```

  可选 `TASKMIND_AI_BASE_URL`、`TASKMIND_AI_MODEL` 覆盖默认端点与模型；失败会自动写诊断包并打印路径。
- 离线回归覆盖 AI 瞬时失败自动重试一次与诊断包内容（`crates/core/tests/services.rs`）。

评估与路线见 `../../doc/ai/02-Rust 全量重写评估.html`。

## 构建

```bash
cargo build -p taskmind-app
cargo run -p taskmind-app
cargo test -p taskmind-app     # egui_kittest 无头 UI 流程 + 媒体/AI 草稿单测

# release 打包（在 srccode/taskmind-rs 目录）
cargo build --release -p taskmind-app
mkdir -p release
cp target/release/taskmind-app.exe release/TaskMind-0.3.4-portable.exe
# 以 Python/Compress-Archive 生成 release/TaskMind-0.3.4-portable.zip（内含 TaskMind-0.3.4-portable/TaskMind.exe）
makensis packaging/installer.nsi   # 需 NSIS 3.x（脚本内相对路径按 packaging/ 目录解析）
cd release && sha256sum TaskMind-0.3.4-x64.exe TaskMind-0.3.4-portable.exe TaskMind-0.3.4-portable.zip | sed 's/  / */' > SHA256SUMS.txt && sha256sum -c SHA256SUMS.txt
```

> 本机默认使用 `stable-x86_64-pc-windows-msvc` 工具链（需 MSVC Build Tools 2022）；`C:\Users\64848\.cargo\bin` 已加入用户级 PATH（2026-12-17），新开终端可直接使用 `cargo`。
