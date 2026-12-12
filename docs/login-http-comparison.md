# 旧版 JS 与 Next 的 BJUT 校园网登录报文对照

## 并发选址前的报文对照

修改后的 Next 与旧版 JS 的五条认证路由已在本机 HTTP/HTTPS 接收端重新对照。34 组场景各运行两个版本，每版收到 65 条请求。比较原始请求行、按发送顺序排列的头行、正文和函数成功或失败的结果，仅归一化随机 `v` 和 `/V6?` 中的 lgn 源站。对并发探测按端点配对，串行认证按到达顺序配对。测试将两版外层目的地映射到相同的本地端口，保留了原始头和正文。[修改后的实测 diff](login-http-parity.diff)

| 覆盖场景 | 两版结果 |
| --- | --- |
| 五条路由分别使用普通凭据、特殊字符，以及包含单引号、ASCII 控制字符和 emoji 的凭据 | 原始编码、空字段、头名大小写、头顺序与 Content-Length 相同 |
| 双栈 HTML 返回有效地址、空属性值、缺少属性、缺少元素 | 第二步均分别发送 IPv6、发送空值、省略键、省略键 |
| 手动认证与自动选路 | 指定入口直接认证。双栈自动选路检查四个门户，全部已通时也执行入口检查。仅 lgn6 模式在 IPv6 已通时跳过认证 |
| 业务拒绝、认证端点 302 无 Location、双栈第一步 403、探测端点 302 | 两版函数结果和后续认证请求数量相同 |
| 第一阶段页面使用 gzip、deflate、裸 deflate、br 或 Axios 支持的压缩别名，以及 302、307、308 跳转 | 两版发出相同的后续请求。压缩 HTML 中的 IPv6 能传到第二步 |

上述抓包使用了按配置顺序选址的版本。当前版本会并发探测组内所有地址，手动和自动认证均使用本轮最先完整返回 HTTP 2xx 的成员，因此探测请求的数量、顺序和最终目的地可能与该抓包不同。前端手动提交和 Tauri 手动登录命令都裁剪学号与密码首尾空白。校园门户的现场认证结果未在本次回环测试中测量。

## 修改前的基线

以下分析和逐包附件记录旧版 `1572fa6` 与修改前 Next `d8d7881` 的行为。旧行号可用 `git show d8d7881:src-tauri/src/network.rs` 对照。

普通字母数字凭据、门户正常返回 IPv6 时，两版五条登录路由的认证字段、顺序和解码值相同。四个 POST 步骤的表单正文逐字节相同，两个 GET 的查询串仅随机数 `v` 不同。Next 会先探测认证入口，地址组可能改变实际目的地。特殊字符的编码和 HTTP 客户端的默认请求头也有差异。双栈第一步缺少 IPv6 字段时，两版第二步发送的字段集合也不同。[完整 HTTP 报文 diff](login-http-capture.diff)

## 比较基线与实测方法

| 项目 | 旧版 | Next |
| --- | --- | --- |
| 本地源码 | `BJUT-auto-login`，提交 `1572fa6`，应用版本 2.1.0 | `BJUT-auto-login-next`，提交 `d8d7881`，应用版本 2.1.0 |
| 实际执行 | Electron 38.2.2 的 Node 22.19.0 运行原始登录函数，Axios 1.13.6、qs 6.15.0、Cheerio 1.0.0-rc.10 | 按项目 Cargo.lock 和特性编译原始 `network.rs`、`settings.rs`，调用 `LoginAttempt::authenticate`，reqwest 0.12.28 |

两版均使用虚构学号 `lab001`，普通密码为 `Demo123`，特殊字符密码为 `A b+c&=~*!:$,中`。双栈正常响应使用文档地址 `2001:db8::42`。

接收器只监听 `127.0.0.1`，在 TCP 或本地 TLS 终点读取 HTTP/1.1 请求行、原始头行和按 `Content-Length` 计数的正文。JS 测试把外层目的地址改到相应接收端，保留原始路径、查询和 Axios 发送过程，设置存储使用内存替身。Next 使用原生完整 URL 地址组，每组一个本地成员。lgn 和 lgn6 的表单请求均经过 TLS，客户端用进程内配置的临时 CA 校验本地证书。报文中的回环 Host、临时端口和 `/check-*` 探测路径属于实验配置。尤其是 Next 的本地 wlgn 成员用了 HTTP，因此该组的本地探测也用 HTTP，默认校园配置的 wlgn 探测用 HTTPS。

19 组场景在两版各跑一次，接收端共收到 **90 条请求**。旧版 24 条携带凭据、12 条用于检测或探测，Next 分别为 23 条和 31 条。每个正常样本都按表单规则解码、保留空值并逐项比对顺序，另行比较原始字节和正文长度。下文所称“实测”指这些本机应用层报文。校园门户是否接受某个变体仍需现场响应和连通性结果。附件保留随机值、实际端口、头字段大小写和到达顺序。[19 组逐包记录](login-http-capture.diff)

## 一、从 JS 函数到 Rust 路由

下表列出源码中的门户地址。Next 的裸地址成员沿用入口协议，完整 URL 成员可以改变协议、主机及端口。

| 旧版调用 | Next 路由 | 携带凭据的请求 | 凭据位置及标志 |
| --- | --- | --- | --- |
| `susheLogin(u,p)` | `Sushe` | `GET http://10.21.221.98:801/eportal/portal/login` | query，`user_account=u@campus`、`user_password=p` |
| `wlgnLogin(u,p)` | `Wlgn` | `GET http://10.21.251.3/drcom/login` | query，`DDDDD=u`、`upass=p`、`0MKKey=123456` |
| `lgn6Login(u,p)`，第三参默认 `false` | `Lgn6` | `POST https://lgn6.bjut.edu.cn/` | form，`v46s=2&0MKKey=`，仅 IPv6 |
| `lgn6Login(u,p,true)` | `Lgn6Dual` | `POST https://lgn6.bjut.edu.cn/` | form，`v46s=0&0MKKey=`，一次双栈请求 |
| `lgnLogin(u,p)`，导出名 `lgnLogin46` | `LgnDual` | ① 向 lgn6 `POST /V6?<lgn源站>`，② 向 lgn `POST /` | ① `v46s=0&0MKKey=`，② `0MKKey=Login`，传递第一步的 `v6ip` |
| `login(u,p,mode)` | `Auto` | 按连通性和入口可达性选择上面的调用 | `routes()` 可以返回零条、一条或两条路由。直接把 `Auto` 传给 `authenticate()` 会报错 |

旧界面分别调用 `sushe-login`、`wlgn-login`、`lgn6-login`、`lgn6-login-46`、`lgn-login-46`。Next 统一调用 Tauri 的 `login(route, credentials)`。**手动提交时，旧界面对用户名和密码均调用** `trim()`，Next 只对用户名调用。若输入的密码首尾含空格，两版手动登录传给网络层的密码已经不同。本次测试密码的空格位于中间，两版收到的输入相同。[旧版认证函数](https://github.com/GARBAGELINUXGRAPHIC/BJUT-auto-login/blob/1572fa604edbb66c9c741aed6a673da2bf18d598/utils/bjut-auth.js#L175) · [旧版手动入口](https://github.com/GARBAGELINUXGRAPHIC/BJUT-auto-login/blob/1572fa604edbb66c9c741aed6a673da2bf18d598/index.html#L1765) · [Next 界面入口](../src/App.vue#L57) · [Next 路由实现](../src-tauri/src/network.rs#L400)

### GET 的完整字段与顺序

以下两行是普通样本中旧版接收端读到的完整请求行。Next 的同组请求分别把 `v=8357`、`v=125` 换成了 `v=4964`、`v=946`。两个 GET 都是空正文。

```http
GET /eportal/portal/login?callback=dr1003&login_method=1&user_account=lab001%40campus&user_password=Demo123&wlan_user_ip=&wlan_user_ipv6=&wlan_user_mac=000000000000&wlan_ac_ip=&wlan_ac_name=&jsVersion=4.2.1&terminal_type=1&lang=zh-cn&v=8357 HTTP/1.1
GET /drcom/login?callback=dr1002&DDDDD=lab001&upass=Demo123&0MKKey=123456&R1=0&R2=&R3=0&R6=0&para=00&v6ip=&terminal_type=1&lang=zh-cn&jsVersion=4.1&v=125 HTTP/1.1
```

宿舍共 13 个字段，`v` 为 1000–9999，`wlan_user_mac` 固定为十二个零。旧 JS 文件虽有读取网卡 MAC 的函数，宿舍登录实际发送该常量。两版都直接追加 `@campus`。wlgn 共 14 个字段，`v` 为 1–1000。账号直接使用传入值，`para=00` 保留前导零。两条路由均保留空字段的等号。旧版的数字 `login_method: 1` 与 Next 的字符串 `"1"` 最终都是 `login_method=1`。在默认配置下，两者都把账号和密码放进明文 HTTP 请求目标，百分号编码可以还原原值。[宿舍样本](login-http-capture.diff#L9) · [wlgn 样本](login-http-capture.diff#L31)

### POST 的完整正文

| 实际步骤 | 两版普通样本收到的正文 | 字节数 |
| --- | --- | ---: |
| lgn6 仅 IPv6 | `DDDDD=lab001&upass=Demo123&v46s=2&0MKKey=` | 41 |
| lgn6 双栈 | `DDDDD=lab001&upass=Demo123&v46s=0&0MKKey=` | 41 |
| lgn 双栈第一步，发给 lgn6 | `DDDDD=lab001&upass=Demo123&v46s=0&0MKKey=` | 41 |
| lgn 双栈第二步，发给 lgn | `DDDDD=lab001&upass=Demo123&0MKKey=Login&v6ip=2001%3Adb8%3A%3A42` | 63 |

四步的 `Content-Type` 均为 `application/x-www-form-urlencoded`。旧版显式指定类型并传入 `qs.stringify(...)` 得到的字符串，Next 的 `.form(...)` 同时生成正文和类型头。双栈第一步的 `/V6?` 后面直接跟完整源站，无参数名。第二步由客户端解析 HTML 后主动发起。这里的两次 POST 不依赖 HTTP 302 跳转。[两版双栈完整请求](login-http-capture.diff#L105)

## 二、同一个密码在 HTTP 上的三种写法

测试密码是 `A b+c&=~*!:$,中`。下表逐字摘自接收端请求中的 `user_password` 或 `upass` 值。

| 发送路径 | 密码的实际编码 |
| --- | --- |
| JS 宿舍 GET，以及全部 POST（qs） | `A%20b%2Bc%26%3D~%2A%21%3A%24%2C%E4%B8%AD` |
| JS wlgn GET（Axios 的 `params`） | `A+b%2Bc%26%3D~*!:$,%E4%B8%AD` |
| Next 两个 GET 与全部 POST（reqwest） | `A+b%2Bc%26%3D%7E*%21%3A%24%2C%E4%B8%AD` |

旧版宿舍和 POST 把空格写成 `%20`、把星号写成 `%2A`、保留波浪号。旧版 wlgn 已经用 `+` 表示空格，还原样发送本样本的 `!`、`:`、`$` 和逗号。Next 用 `+` 表示空格、保留星号、把波浪号写成 `%7E`。三种编码都把密码中的字面加号写成 `%2B`，把 `&` 和 `=` 写成 `%26` 和 `%3D`，中文“中”的 UTF-8 编码相同。按表单规则解码，三组都还原为原密码。若某门户只做百分号解码、把 `+` 当字面加号，那么含空格密码在旧版宿舍或 POST 与 Next 之间可能出现不同结果。本地记录没有测量校园门户的解码器。[宿舍编码](login-http-capture.diff#L154) · [wlgn 编码](login-http-capture.diff#L176)

以 lgn6 仅 IPv6 为例，下面是实际 POST 的相关差异。长度按编码后的字节计算。其他两个使用 `v46s=0` 的 POST 也从 74 变为 72 字节，带示例 IPv6 的最终 POST 从 96 变为 94 字节。[完整 POST 头与正文](login-http-capture.diff#L198)

```diff
-Content-Length: 74
+content-length: 72
-DDDDD=lab001&upass=A%20b%2Bc%26%3D~%2A%21%3A%24%2C%E4%B8%AD&v46s=2&0MKKey=
+DDDDD=lab001&upass=A+b%2Bc%26%3D%7E*%21%3A%24%2C%E4%B8%AD&v46s=2&0MKKey=
```

### 默认请求头

| 本次 HTTP/1.1 认证请求 | JS | Next |
| --- | --- | --- |
| `Accept` | `application/json, text/plain, */*` | `*/*` |
| `User-Agent` | `axios/1.13.6` | 未发送 |
| `Accept-Encoding` | `gzip, compress, deflate, br` | 未发送 |
| `Connection` | `close` | 未显式发送 |
| `Host` | 本地接收端及端口 | 同一认证步骤使用相同本地接收端及端口 |
| `Content-Type` / `Content-Length` | GET 均无，POST 均有 | GET 均无，POST 均有 |

旧版使用 `Host`、`Content-Length` 等拼写，Next 的实测头名为小写。HTTP 头名不区分大小写。两版样本均未发送 `Cookie`、`Authorization`、`Origin` 或 `Referer`。这些观测来自指定依赖和本地 HTTP/1.1 连接。服务端对报文一律回 `Connection: close`，因此不能从本次会话统计推算校园环境的连接复用率。[完整请求头样本](login-http-capture.diff#L53)

## 三、lgn 双栈的两个独立差异

**第一步会把哪个 lgn 地址告诉 lgn6？** 旧版默认发送 `POST /V6?https://lgn.bjut.edu.cn`。若启用 lgn 地址覆写，网络拦截器会替换查询中的域名。Next 先选定本轮 lgn 成员，再拼接其源站。域名成员胜出时可以和旧版默认值一致。即使用户没有修改默认配置，IP 成员 `172.30.201.10` 胜出时也会生成 `/V6?https://172.30.201.10`。完整 URL 成员会带上其协议和非默认端口，丢弃探测路径。本地实测旧版为 `/V6?https://lgn.bjut.edu.cn`，Next 为 `/V6?https://127.0.0.1:55250`。其中 `55250` 是本地 lgn 成员，收到第一步 POST 的 lgn6 在 `55249`。[旧版地址覆写](https://github.com/GARBAGELINUXGRAPHIC/BJUT-auto-login/blob/1572fa604edbb66c9c741aed6a673da2bf18d598/utils/network-settings.js#L84) · [Next 源站选择](../src-tauri/src/network.rs#L458) · [双栈抓包](login-http-capture.diff#L105)

**第一步返回的 HTML 决定第二步有几个字段。** 两版都选择首个 `input[name=v6ip]`。旧版取 Cheerio 的 `.val()`，qs 会省略值为 `undefined` 的键。Next 读取 `value` 属性并对缺失值使用空字符串，随后总是加入 `v6ip`。以下四种 HTML 都返回 HTTP 200，两版都发出了第二步。

| 第一步响应中的元素 | JS 第二步正文末尾 | Next 第二步正文末尾 |
| --- | --- | --- |
| `<input name="v6ip" value="2001:db8::42">` | `&0MKKey=Login&v6ip=2001%3Adb8%3A%3A42` | 相同 |
| `<input name="v6ip" value="">` | `&0MKKey=Login&v6ip=` | 相同 |
| `<input name="v6ip">`，缺少 value 属性 | `&0MKKey=Login` | `&0MKKey=Login&v6ip=` |
| 整页没有该 input | `&0MKKey=Login` | `&0MKKey=Login&v6ip=` |

这里服务端能区分“没有这个键”和“键存在且值为空”。门户是否对二者作相同处理，需要服务端证据。两版取不到非空 IPv6 时都会记警告并继续。若第一步直接返回 HTTP 403，两版都报错并停止，接收端均未收到第二个 POST。[元素缺失](login-http-capture.diff#L303) · [显式空值](login-http-capture.diff#L354) · [属性缺失](login-http-capture.diff#L405) · [第一步 403](login-http-capture.diff#L456)

## 四、为什么抓到的请求数量和目的地会变

手动指定路由时，旧版直接调用对应 JS 函数。Next 跳过登录前的公网连通性检查，但仍须为本轮涉及的门户选出可用成员。每组并发 GET，首个返回 2xx 的成员胜出，本轮缓存结果。探测不跟随重定向，认证请求使用另一套可跟随重定向的客户端。配置的认证请求超时在两版都是 5 秒。如果旧版能登录、Next 连认证请求行都没有，入口探测的状态码和目的端口能解释这种情况。[旧版选路](https://github.com/GARBAGELINUXGRAPHIC/BJUT-auto-login/blob/1572fa604edbb66c9c741aed6a673da2bf18d598/utils/bjut-auth.js#L51) · [Next 成员探测](../src-tauri/src/network.rs#L248) · [Next 本轮复用](../src-tauri/src/network.rs#L316)

| 手动选择 | 旧版实测顺序 | Next 实测顺序（每组一个成员） |
| --- | --- | --- |
| 宿舍 / wlgn | 认证 GET | 入口探测 GET → 认证 GET |
| lgn6 仅 IPv6 / lgn6 双栈 | 认证 POST | 入口探测 GET → 认证 POST |
| lgn 双栈 | lgn6 POST → lgn POST | **先探测 lgn，再探测 lgn6** → lgn6 POST → lgn POST |

默认宿舍探测 `http://10.21.221.98/` 的 80 端口，认证走 801。wlgn 探测 `https://wlgn.bjut.edu.cn/`，认证模板却是 `http://10.21.251.3/drcom/login`。这两个入口的探测与认证使用不同端口，wlgn 还改变了协议。Next 对裸 IP/域名成员，HTTP 数字主机的登录请求连接胜出地址，保留原始 `Host`（宿舍含 `:801`，wlgn 为 `10.21.251.3`）。HTTPS 域名入口保留原域名用于 Host 与 TLS 校验，解析到胜出地址。完整 URL 成员则使用该 URL 的协议和主机，优先采用成员显式的非默认端口，否则沿用原请求的显式端口。成员路径用于根入口探测，认证改回协议规定的路径。[Next 默认地址组](../src-tauri/src/settings.rs#L44) · [Next 目的地址与 Host 构造](../src-tauri/src/network.rs#L130)

旧版普通双栈模式默认关闭覆写，每个入口至多使用一个配置的覆写地址。Next 默认宿舍组有一个成员，wlgn、lgn、lgn6 各有域名和 IP 两个成员。真实校园网中同一轮可看到多个并发探测，表中的单成员计数只适用于本次配置。旧版仅 lgn6 模式还强制启用 lgn6 的 IP 覆写，Next 在该模式下仍从 lgn6 地址组选择。[旧版模式与覆写](https://github.com/GARBAGELINUXGRAPHIC/BJUT-auto-login/blob/1572fa604edbb66c9c741aed6a673da2bf18d598/utils/network-settings.js#L45) · [Next 选路](../src-tauri/src/network.rs#L332)

### Auto 会选择哪些认证包

| 模式及连通性 | 两版选择的认证步骤 |
| --- | --- |
| 双栈，IPv4、IPv6 均通 | 无认证包。显式运行自动选择入口时，本次旧版仍探测四个门户，Next 在连通性检查后提前返回 |
| 双栈，仅 IPv4 通 | lgn6 可达时发 `Lgn6`（`v46s=2`），否则报告 lgn6 不可达 |
| 双栈，IPv4、IPv6 均不通 | 优先 wlgn，随后补 lgn6 仅 IPv6。若 wlgn 不可达，依次选择宿舍、lgn 双栈 |
| 双栈，仅 IPv6 通 | 依次选择 wlgn、宿舍、lgn 双栈中首个可用入口。选 wlgn 时只发 wlgn |
| 仅 lgn6 模式 | 自动流程在 IPv6 已通时跳过认证，否则使用 `Lgn6`。手动强制入口也归到 `Lgn6` |

双栈全断且门户都可达的本地样本，两版都先发 `GET /drcom/login`、后发 `POST /` 且 `v46s=2`。每版的 8 条请求包括 2 条连通性检测、4 条入口探测和 2 条认证。Next 复用前面选中的成员。若先前 lgn6 探测失败，wlgn 后补 IPv6 的分支仍会选 lgn6。旧版直接 POST，Next 会再尝试选定可用的 lgn6 成员。双栈已通时显式自动选择实测为旧版 6 条、Next 2 条，均无凭据。这里的计数止于选路及认证函数返回，界面随后发起的复查、流量查询以及后台轮询属于外层流程。[全断样本](login-http-capture.diff#L557) · [已通样本](login-http-capture.diff#L657) · [Next 选择规则](../src-tauri/src/network.rs#L545)

## 五、响应怎样影响登录结果

| 本地服务端行为 | 旧版实测 | Next 实测 |
| --- | --- | --- |
| 宿舍认证返回 HTTP 200，正文为 `dr1003({"result":0,"msg":"fixture denied"});` | 认证函数正常返回 | 认证函数正常返回 |
| 宿舍认证返回 HTTP 302，**无 Location** | Axios 按最终状态码报错 | `error_for_status_ref()` 接受 302，认证函数正常返回 |
| 仅宿舍入口探测返回 302，认证端点若收到请求则返回 200 | 手动宿舍函数直接发认证 GET，收到 200 | 唯一成员探测失败，返回“没有可用的目标地址”，共 0 条认证 GET |
| lgn 双栈第一步返回 HTTP 403 | 报错，0 条第二步 POST | 报错，0 条第二步 POST |

旧版登录函数用 Axios 默认的 2xx 成功条件。Next 读取响应正文并记录状态，将 4xx/5xx 作为状态错误。两版登录函数均未把宿舍或 wlgn 的 JSONP `result` 当作登录成功条件。旧版会输出响应，wlgn 还会把完整 Axios 响应对象写到控制台。Next 的调试日志对响应中常见形式的账号和密码做替换。两版手动流程在认证请求正常返回后约 5 秒复查连通性，双栈模式要求 IPv4 和 IPv6 均通，仅 lgn6 模式检查 IPv6。本地的“函数正常返回”只能证明本次请求的处理结果。[业务拒绝](login-http-capture.diff#L491) · [认证 302](login-http-capture.diff#L514) · [探测 302](login-http-capture.diff#L538) · [Next 响应处理](../src-tauri/src/network.rs#L377) · [Next 连通性复查](../src-tauri/src/runtime.rs#L233)

已有网络与认证模式测试共通过 16 项。旧版运行 `node --test scripts/network.test.js scripts/auth-mode.test.js`，9 项通过。Next 运行 `cargo test --locked --offline --manifest-path src-tauri/Cargo.toml network::tests`，7 项通过。这两组测试覆盖 Host 保留、地址组选择等行为，本文 90 条报文来自前述独立接收器。[旧版网络测试](https://github.com/GARBAGELINUXGRAPHIC/BJUT-auto-login/blob/1572fa604edbb66c9c741aed6a673da2bf18d598/scripts/network.test.js#L19) · [Next 网络测试](../src-tauri/src/network.rs#L685)
