# BJUT 校园网自动认证

Tauri 2 桌面客户端，使用 Rust 处理校园网认证和后台检测，使用 Vue 3 与 Apptify 显示认证信息、网络状态、流量和日志。关闭窗口后会继续在托盘运行，可从托盘重新打开或退出。

## 运行

安装 Node.js 22、Rust 及所在平台的 Tauri 桌面构建依赖。Windows 使用 MSVC 和 WebView2，macOS 使用 Xcode Command Line Tools，Linux 使用 WebKitGTK 4.1。Linux 还需安装 D-Bus 与托盘开发包。[Tauri 平台环境说明](https://v2.tauri.app/start/prerequisites/)

在项目根目录执行以下命令。

~~~sh
npm ci
npm start
~~~

WebStorm 中选择运行配置 `Desktop` 并点击 ▶，即可启动完整桌面应用（`npm start`）。`Web Preview` 仅启动网页界面（`npm run dev`）；另外提供 `Build Desktop`、`Build Web` 和 `Test` 配置。桌面启动会自动启动前端，无需同时运行 `Web Preview`。

运行 `npm test` 执行 Rust 回归测试，`npm run build:web` 检查 Vue 类型并构建界面，`npm run build` 为当前平台打包。构建产物位于 `src-tauri/target/release/bundle`。仓库的 Desktop verification 工作流分别在 Windows、macOS 和 Ubuntu 上测试，并生成 NSIS、DMG 和 DEB 安装包。

## 认证和设置

填写学号、密码后自动加密保存。手动认证和断网自动认证会按当前连通性选择宿舍、wlgn、lgn 或 lgn6。也可以直接点击特定入口。高级设置中，宿舍、wlgn、lgn 和 lgn6 各有独立的地址群组。组内可增删 IPv4、IPv6、域名和 HTTP(S) 地址。每次认证都会并发 GET 探测对应群组，使用首个返回 2xx 的成员按该入口原有的协议登录。清空群组后，该入口将不可用。直接填写 IP 或域名会沿用入口的协议和认证主机名。填写完整网址会使用指定的协议和主机，网址中的路径可用于 GET 探测。仅 lgn6 模式只检测 IPv6。高级设置也支持修改连通性测试网址和日志等级。

首次运行会从旧版 Electron 的配置目录导入偏好。旧版加密凭证需要在新版首次使用时重新输入。新版通过系统凭证库保护加密密钥。首次保存时若凭证库不可用，则使用本机绑定的加密存储，并在日志中提示。

## TCP 保活 Beta

默认沿用 HTTP 轮询，初始间隔为 10 秒。在「设置 → 高级设置 → 后台检测方式」选择「TCP 保活 (Beta)」后，连接空闲达到主页设定的轮询间隔时开始探测，未收到应答时每隔 1 秒补探一次。

- 启动时先用配置的测试网址核实校园网连接。随后在相应主机和端口维持 TCP 连接，双栈模式各维持一条 IPv4 和 IPv6 连接。探测由操作系统内核发送。
- TCP 稳定期间停止定时 HTTP 连通性请求。点「刷新」可重新获取网络状态和流量。超过 30 秒后重新聚焦窗口也会刷新。
- 首次建连失败或已有连接中断时，应用立即新建一组 TCP 保活连接。成功后直接用新连接继续监测。若新建失败，则用 HTTP 检查所需地址族的连通性，按自动认证设置处理，并在主页设定的轮询间隔后再次检查。
- 更改检测方式、时间或网络配置，以及系统唤醒时，都会重新建立检测。测试服务器有自己的空闲连接超时策略，短于保活时间时可能频繁关闭连接。「运行日志」会显示关闭和重连。

TCP 参数只应用于客户端创建的套接字。可单独运行 `cargo test --manifest-path src-tauri/Cargo.toml -p bjut-tcp-keepalive`，使用 IPv4 和 IPv6 回环套接字验证内核参数、空闲期间应用层数据量、断开和重连。
