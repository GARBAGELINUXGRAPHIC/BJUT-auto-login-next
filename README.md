# BJUT 校园网自动认证

Tauri 2 桌面客户端，使用 Rust 处理校园网认证和后台检测，使用 Vue 3 与 Apptify 显示认证信息、网络状态、流量和日志。关闭窗口后会继续在托盘运行，可从托盘重新打开或退出。

## 运行

安装 Node.js 22、Rust 及所在平台的 Tauri 桌面构建依赖。Windows 使用 MSVC 和 WebView2，macOS 使用 Xcode Command Line Tools，Linux 使用 WebKitGTK 4.1。Linux 还需安装 D-Bus 与托盘开发包。[Tauri 平台环境说明](https://v2.tauri.app/start/prerequisites/)

在项目根目录执行以下命令。

~~~sh
npm ci
npm start
~~~

WebStorm 中选择运行配置 `Desktop` 并点击 ▶，即可启动完整桌面应用（`npm start`）。`Web Preview` 仅启动网页界面（`npm run dev`，在预览地址加上 `?preview=online` 可用示例数据检查交互）；另外提供 `Build Desktop`、`Build Web` 和 `Test` 配置。桌面启动会自动启动前端，无需同时运行 `Web Preview`。

运行 `npm test` 执行 Rust 回归测试，`npm run build:web` 检查 Vue 类型并构建界面，`npm run build` 为当前平台打包。构建产物位于 `src-tauri/target/release/bundle`。仓库的 Desktop verification 工作流分别在 Windows、macOS 和 Ubuntu 上测试，并生成 NSIS、DMG 和 DEB 安装包。

向 `main` 推送含 `V3.0.1` 这类版本号的提交会触发 `Release` 发布。安装包沿用旧版命名，包含一个支持三种架构的 Windows 安装程序、两个 macOS DMG 和两个 Linux AppImage。发布完成后仍调用 `checkNewRelease`，客户端继续通过原有接口获取版本号和更新说明。更新服务及下载页的 Release 数据源需指向 `GARBAGELINUXGRAPHIC/BJUT-auto-login-next`。

## 认证和设置

在主页「认证信息」中按学号选择账号，点击「管理」可查看、添加、删除或修改账号和密码。账号会加密保存在本机。手动登录和断网自动认证都使用当前所选账号。主页「设置」提供自动认证开关，轮询间隔可在「高级设置」中按秒输入，最短为 5 秒。

「网络状态」中的「刷新」只检测网络连通性。「流量信息」右上角的「刷新」只查询流量和余额。两张卡片分别显示各自的更新时间。

手动认证和断网自动认证会按当前连通性选择宿舍、wlgn、lgn 或 lgn6，也可以直接点击特定入口。高级设置中，每个入口都有独立的地址组，可增删 IPv4、IPv6、域名和 HTTP(S) 地址。

双栈模式自动选路时会同时探测四个入口，手动指定路由时只探测该路由需要的入口。每个入口都会并发 GET 组内所有地址，最先完整返回有效 HTTP 2xx 响应的地址负责该入口本轮的认证。下一轮重新探测。仅 lgn6 模式只检测 IPv6 连通性，认证时同样并发探测 lgn6 组内所有地址。

清空地址组会停用该入口。直接填写 IP 或域名会沿用入口的协议和认证主机名。填写完整网址会使用指定的协议和主机，网址中的路径可用于 GET 探测。高级设置也支持修改连通性测试网址和日志等级。认证接口与旧版 JS 的逐包对照见[登录报文对照](docs/login-http-comparison.md)。

首次运行会从旧版 Electron 的配置目录导入偏好。旧版加密凭证需要在新版首次使用时重新输入。新版通过系统凭证库保护加密密钥。首次保存时若凭证库不可用，则使用本机绑定的加密存储，并在日志中提示。

## 后台检测方式

默认使用 HTTP 轮询，启动时立即检测，之后按设定的间隔检测，初始间隔为 10 秒。两种模式都直接使用本轮 HTTP 检查结果选择认证入口。启用自动认证时，检查失败即进入登录流程。

### HTTP 保活 (Beta)

按轮询间隔在同一条 HTTP/1.1 连接上发送 GET，支持 HTTP 和 HTTPS。双栈模式分别限定 IPv4 和 IPv6，仅 IPv6 模式只建立 IPv6 连接。连接遵循系统路由（包括 TUN），不使用系统 HTTP 代理，也不额外开启内核 TCP 保活。

联网探测连接断开时立即复查。若服务器每次响应都关闭连接，连续复查会受轮询间隔限制。每轮联网检测成功后刷新流量，流量查询独立复用 lgn 或 lgn6 连接，连接失效时重新从地址组择优，不触发网络复查。登录和注销流程保持不变。

“测试”按钮只检查连通性。服务器不支持复用时，应用会新建连接继续检测。旧版 TCP 保活配置沿用原有标识，自动使用 HTTP 保活。
