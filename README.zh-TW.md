# DeskDuet

[English](README.md) | 繁體中文

[![ci](https://github.com/fcwu/deskduet/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/fcwu/deskduet/actions/workflows/ci.yml)

*A desktop for humans and AI, in harmony.*

DeskDuet 把 Ubuntu 或 Debian 桌面裝進 Docker 容器，直接在瀏覽器裡打開。你隨時都能進去看：Wayland 桌面有影像也有聲音，想接手就直接拿滑鼠。

你的 AI agent 同時在同一個桌面上工作，透過 MCP 或 HTTP API 截圖、操作滑鼠鍵盤，也能用 DevTools protocol 操作瀏覽器。它點的每一下你都看得到。

桌面有 Xfce、Ubuntu 外觀的 GNOME，或 Wayland 上的 labwc。

DeskDuet 到 6.x 為止叫 `docker-ubuntu-vnc-desktop`。那些 image 留在 `ghcr.io/fcwu/docker-ubuntu-vnc-desktop`，不再更新；請改用 `ghcr.io/fcwu/deskduet`。

容器的 entrypoint 是一支 Rust 程式 `vncd`。它啟動 VNC server 和桌面並維持運作，同時提供瀏覽器用戶端、VNC WebSocket 橋接和一組小型 HTTP API。細節見 [ARCHITECTURE.md](ARCHITECTURE.md)。

- [快速開始](#快速開始)
- [功能](#功能)
- [環境變數](#環境變數)
- [Wayland 桌面的影音](#wayland-桌面的影音)
- [放在 reverse proxy 後面](#放在-reverse-proxy-後面)
- [額外程式](#額外程式)
- [Agent API 與 MCP](#agent-api-與-mcp)
- [疑難排解](#疑難排解)
- [授權](#授權)

## 快速開始

啟動容器，開 `6080` port：

```shell
docker run -p 6080:80 -v /dev/shm:/dev/shm ghcr.io/fcwu/deskduet
```

瀏覽 http://127.0.0.1:6080/

<img src="screenshots/ubuntu-26.04-xfce4.jpg" width=700/>

工具列浮在頁面頂端中央，滑鼠離開兩秒後會收起，只留一個小把手；滑鼠碰到把手才會再出現，按圖釘可以讓它一直顯示。工具列上有兩個設定要注意：

- **聲音預設關閉。** `labwc` 和 Ubuntu 26.04 的 `gnome` 要按橘色的喇叭按鈕才聽得到桌面的聲音；每次打開頁面都會從靜音開始。按鈕在 WebRTC 畫面開始播放後才出現。其他 image 沒有聲音。
- **桌面大小跟著瀏覽器視窗。** 想固定大小，到設定（齒輪）關掉 **Resize desktop with window**；瀏覽器會記住這個選擇。

### Image tag

Image 發佈在 `ghcr.io/fcwu/deskduet`，支援 `linux/amd64` 和 `linux/arm64`。每個 release 發佈 `<version>-<base>-<flavor>` 格式的 tag；`<version>` 和 `latest` 指向最新 release 的 `<version>-ubuntu-26.04-xfce4`。

| Base | Tag |
|------|-----|
| Ubuntu 26.04 | `<version>-ubuntu-26.04-xfce4`、`<version>-ubuntu-26.04-gnome`、`<version>-ubuntu-26.04-labwc` |
| Ubuntu 24.04 | `<version>-ubuntu-24.04-xfce4`、`<version>-ubuntu-24.04-gnome` |
| Debian 13 | `<version>-debian-13-xfce4`、`<version>-debian-13-gnome` |

除了 `latest`，每個 tag 都以 release 版本開頭，例如 `7.0.0-ubuntu-26.04-xfce4`。要自己 build，見 [DEVELOPMENT.md](DEVELOPMENT.md#build-and-run)。

依需求挑 flavor：

| Flavor | 桌面 | 顯示 | 影音 | 閒置記憶體 |
|--------|------|------|------|-----------|
| `xfce4` | Xfce | X11 | 無 | 約 130 MiB |
| 24.04 與 Debian 13 的 `gnome` | GNOME Shell | X11 | 無 | 約 460 MiB |
| `labwc` | labwc 加 waybar，輕量 | Wayland | 有，走 WebRTC | 約 80 MiB |
| 26.04 的 `gnome` | Ubuntu Desktop（GNOME Shell 50） | Wayland | 有，走 WebRTC | 約 950 MiB |

記憶體在 arm64 上量測。Ubuntu 上的 `gnome` 跟剛裝好的 Ubuntu Desktop 長得一樣：Yaru 主題、Ubuntu 桌布和 dock。容器裡沒有 systemd 和 logind，所以沒有電源管理和螢幕鎖定。

<img src="screenshots/ubuntu-24.04-gnome.jpg" width=700/>

## 功能

- **影音**：`labwc` 和 Ubuntu 26.04 的 `gnome` 透過 WebRTC 傳畫面和聲音；見 [Wayland 桌面的影音](#wayland-桌面的影音)。
- **Agent API 與 MCP**：截圖、滑鼠、鍵盤、視窗列表和瀏覽器；見 [Agent API 與 MCP](#agent-api-與-mcp)。
- **桌面大小跟著瀏覽器視窗**，或用 `RESOLUTION=1920x1080` 固定。
- **拖檔案進桌面**，檔案存到使用者家目錄。
- **輸入中文、日文、韓文**，用你電腦上的輸入法。
- **剪貼簿**雙向同步；自動同步需要 HTTPS 或 `localhost`。
- **Chromium** 每個 image 都有。
- **HTTPS 與子路徑**：透過 reverse proxy；見 [放在 reverse proxy 後面](#放在-reverse-proxy-後面)。
- **額外程式**跟著桌面啟動、結束後自動重啟；見 [額外程式](#額外程式)。

## 環境變數

不設任何變數就能用。例如要把桌面放在區網上、加上密碼，並用自己的帳號而不是 root 操作：

```shell
docker run -d -p 6080:80 \
  -e WEB_PASSWORD=web-secret \
  -e USER=doro -e PASSWORD=sudo-secret \
  -v /dev/shm:/dev/shm ghcr.io/fcwu/deskduet
```

| 變數 | 預設 | 說明 |
|------|------|------|
| `USER` | `root` | 桌面使用者，第一次啟動時建立並給 `sudo` 權限；桌面以這個使用者執行 |
| `PASSWORD` | `ubuntu` | `USER` 的密碼，給 `sudo` 用；root 不使用 |
| `LANG` | `C.UTF-8` | 桌面的 locale；image 裡有的 UTF-8 locale 都可以設 |
| `WEB_PASSWORD` | | 網頁用戶端與 HTTP API 的密碼，見[密碼](#密碼) |
| `HTTP_PORT` | `80` | 容器內網頁用戶端的 port |
| `RELATIVE_URL_ROOT` | | 同時在 `/<prefix>/` 下提供服務；見 [子路徑](#子路徑) |
| `AGENT_API` | `true` | 設 `false` 關閉給 AI agent 用的截圖、輸入、MCP 和瀏覽器 endpoint；見 [Agent API 與 MCP](#agent-api-與-mcp) |
| `CONTROL` | `shared` | 啟動時誰控制桌面：`person`、`agent` 或 `shared`；見[誰在控制桌面](#誰在控制桌面) |
| `TOP_BAR` | | 每個頁面都用頂端列取代 dock，例如 `action,logout`；`none` 表示不顯示任何控制；見[頂端列](#頂端列) |
| `RESOLUTION` | 跟著瀏覽器視窗 | 固定解析度，例如 `1920x1080` |
| `VNC_PASSWORD` | | 只給連 5900 port 的 VNC viewer 用，見[密碼](#密碼) |
| `XVNC_ARGS` | | 額外的 [Xvnc](https://tigervnc.org/doc/Xvnc.html) 參數，例如 `-ZlibLevel 1`；Wayland 上會忽略並印出警告 |
| `WEBRTC_PORT` | `8443` | 僅 Wayland：WebRTC 串流的 UDP port；用 `-p 8443:8443/udp` 開出來 |
| `WEBRTC_HOST` | 頁面網址的 host | 僅 Wayland：瀏覽器送 WebRTC 串流的目標位址；見 [Wayland 桌面的影音](#wayland-桌面的影音) |
| `VNCD_LOG` | `info` | `vncd` 的 log filter，例如 `debug` |

`PASSWORD`、`WEB_PASSWORD`、`VNC_PASSWORD` 會從桌面所有程序的環境變數中移除。

### 密碼

`WEB_PASSWORD` 保護網頁、VNC WebSocket 和所有 `/api/` 路徑。瀏覽器會看到登入頁；腳本和 agent 帶 `Authorization: Bearer <password>`。沒設的話，連得到這個 port 的人都能操作桌面。

`VNC_PASSWORD` 只給連 5900 port 的 VNC viewer 用。VNC 只取前 8 個字元，加密也弱，所以 5900 port 不要對外開，或只綁 `127.0.0.1`。

## Wayland 桌面的影音

`labwc` 和 Ubuntu 26.04 的 `gnome` 透過 WebRTC 把桌面以 H.264 影像加 Opus 聲音送到瀏覽器，host 不需要音效裝置或 kernel module。鍵盤滑鼠仍走 VNC。除了網頁 port 也要開 WebRTC 的 UDP port，打開頁面後按工具列的喇叭按鈕開聲音：

```shell
docker run -p 6080:80 -p 8443:8443/udp ghcr.io/fcwu/deskduet:<version>-ubuntu-26.04-labwc
```

`labwc` 是輕量的選擇：[labwc](https://labwc.github.io) compositor 加 waybar 面板、foot 終端機和 Chromium，閒置約 80 MiB。為了省記憶體，這裡的 Chromium 不支援 WebGL，改用軟體繪圖。26.04 的 `gnome` 是完整的 Ubuntu Desktop（GNOME Shell 50），因為 GNOME Shell 用軟體繪圖，閒置約 950 MiB。

<img src="screenshots/ubuntu-26.04-labwc.jpg" width=700/>

- 所有觀看者共用一個 UDP port `8443`；要換 port，設 `WEBRTC_PORT` 並開那個 port。瀏覽器 5 秒內連不到時，頁面改顯示 VNC 畫面。加上 `?webrtc=0` 只用 VNC。
- Reverse proxy 不轉送 UDP，放在 proxy 後面時把 `WEBRTC_HOST` 設成瀏覽器連得到的 Docker host 位址。沒有 TURN server。
- `labwc` 設了 `VNC_PASSWORD` 時，連 5900 port 的 VNC viewer 也會要使用者名稱：就是桌面使用者，沒設 `USER` 時是 `root`。viewer 必須支援 Apple Remote Desktop 認證。26.04 的 `gnome` 只認 `VNC_PASSWORD` 的前 8 個字元。
- `labwc` 的 `/api/windows` 不提供視窗位置和大小，因為 Wayland 不讓其他程式知道視窗在哪。
- GNOME 的檔案管理員（Files）不能以 root 執行：要用就設 `USER`。

## 放在 reverse proxy 後面

容器只提供 HTTP。要 HTTPS，就在前面放一個終結 TLS 的 reverse proxy，把所有請求轉到 HTTP port，包含 WebSocket upgrade（`/websockify` 和 `/api/clipboard`）。

瀏覽器的剪貼簿自動同步需要 HTTPS 或 `http://localhost`，遠端使用者應該透過 TLS proxy 連線。

**Caddy** 會自己申請和更新憑證，預設就轉送 WebSocket upgrade。桌面容器可用 `desktop:80` 連到時的 `Caddyfile`：

```
desktop.example.com {
	reverse_proxy desktop:80
}
```

本機測試時，site address 用 `localhost` 並加上 `tls internal`，就會拿到自簽憑證。

![透過 Caddy 以 HTTPS 連線的桌面](screenshots/reverse-proxy-caddy-https.jpg)

**nginx** 要明確轉送 upgrade header，並給閒置的 VNC 和 `/api/state` 連線長 timeout：

```nginx
map $http_upgrade $connection_upgrade {
    default upgrade;
    ''      close;
}

server {
    listen 443 ssl;
    server_name desktop.example.com;
    ssl_certificate     /etc/nginx/ssl/desktop.crt;
    ssl_certificate_key /etc/nginx/ssl/desktop.key;

    location / {
        proxy_pass http://127.0.0.1:6080;
        proxy_http_version 1.1;
        proxy_set_header Upgrade $http_upgrade;
        proxy_set_header Connection $connection_upgrade;
        proxy_set_header Host $host;
        proxy_read_timeout 1d;
        proxy_buffering off;
    }
}
```

**Cloudflare Tunnel**（`cloudflared`）不需要憑證也不用開 port：把 public hostname 指到容器的 HTTP 服務，例如 `http://desktop:80`。WebSocket 不用額外設定。用 Cloudflare Access 或 `WEB_PASSWORD` 保護這個 hostname，否則任何拿到網址的人都能用這個桌面。

### 子路徑

要在 `https://example.com/desk/` 這種子路徑下提供桌面，把 `RELATIVE_URL_ROOT` 設成不含前後斜線的路徑，proxy 原封不動轉送 `/desk/`，不要拿掉前綴：

```shell
docker run -p 6080:80 -e RELATIVE_URL_ROOT=desk ghcr.io/fcwu/deskduet
```

之後 `http://127.0.0.1:6080/desk/` 和根路徑都能開桌面。

## 額外程式

`/etc/supervisor/conf.d/*.conf` 裡的 `[program:<name>]` 區段會在桌面啟動後執行，結束後自動重啟。支援的 key：`command`、`user`、`directory`、`environment`、`priority`、`autostart`。這些程式會拿到 `DISPLAY=:1`；Wayland 上改拿 `WAYLAND_DISPLAY` 和 Xwayland 的 `DISPLAY=:0`，GNOME on Wayland 還有 `XAUTHORITY`。

```ini
[program:clock]
command=/usr/bin/xclock
user=doro
```

```shell
docker run -p 6080:80 -e USER=doro -v ${PWD}/clock.conf:/etc/supervisor/conf.d/clock.conf ghcr.io/fcwu/deskduet
```

只想在桌面啟動時跑一次的指令，放一個 `.desktop` 檔到桌面使用者的 `~/.config/autostart`。

## Agent API 與 MCP

AI agent 可以透過 HTTP 或 [MCP](https://modelcontextprotocol.io) 截圖、點擊、打字、列出視窗，不需要 VNC client，image 裡也不用 `xdotool`。

```shell
docker run -p 6080:80 -e WEB_PASSWORD=secret \
  -v /dev/shm:/dev/shm ghcr.io/fcwu/deskduet
```

加到 Claude Code 當 MCP server：

```shell
claude mcp add --transport http desktop http://localhost:6080/api/mcp \
  --header "Authorization: Bearer secret"
```

然後直接用一般的話問 Claude，例如：

- 「截一張桌面的圖，告訴我開了什麼。」
- 「開終端機，執行 `uname -a` 和 `df -h /`，告訴我結果。」
- 「開 Chromium 到 https://example.com，捲到最下面，告訴我連結文字。」
- 「把 Chromium 視窗拖到螢幕右下角。」
- 「在 Chromium 開 http://host.docker.internal:3000，用測試帳號註冊，告訴我有沒有哪頁壞掉。」（`host.docker.internal` 是 Docker host；Linux 上 `docker run` 要加 `--add-host host.docker.internal:host-gateway`。）

MCP 工具有 `screenshot`、`click`、`move`、`drag`、`scroll`、`key`、`type`、`list_windows`、`wait`。同樣的操作用 HTTP：

```shell
curl -H 'Authorization: Bearer secret' -o screen.png 'http://localhost:6080/api/screenshot?max_width=1280'
curl -H 'Authorization: Bearer secret' -H 'Content-Type: application/json' http://localhost:6080/api/input -d '{"actions": [
  {"type": "click", "x": 640, "y": 400},
  {"type": "type", "text": "中文 hello"},
  {"type": "key", "keys": "ctrl+s"}
]}'
curl -H 'Authorization: Bearer secret' http://localhost:6080/api/windows
curl -H 'Authorization: Bearer secret' -H 'Content-Type: application/json' http://localhost:6080/api/wait -d '{"until": "idle", "idle_ms": 1000}'
```

- 座標是螢幕像素。縮小的截圖會在 `X-Screen-Width`/`X-Screen-Height`（HTTP）或文字內容（MCP）附上實際大小。
- 動作：`move`、`click`（`button`、`count`）、`down`/`up`、`drag`（`from`、`to`）、`scroll`（`dx`、`dy`，單位是滾輪格數）、`key`（xdotool 名稱，例如 `Return`、`ctrl+shift+t`、`super`）、`type`（任何 UTF-8 文字）、`wait`（`ms`）。整個請求先檢查過才會執行。
- `wait` 省下反覆截圖。`{"until": "change"}` 在畫面跟上一張截圖不同時立刻回來；加 `"since": "now"` 或還沒截過圖時，改跟呼叫當下的畫面比。`{"until": "idle", "idle_ms": 1000}` 在畫面靜止這麼久之後回來，例如網頁載入完。兩者最多等到 `timeout_ms`，預設 10000，上限 60000。`region`（`x`、`y`、`width`、`height`）只看畫面的一部分，例如進度條。回應有 `timed_out` 和 `changed`，只有 `"screenshot": true` 才附截圖，可用 `max_width`/`max_height` 縮小。游標閃爍或面板時鐘不算變化，整個畫面上只多打一個字也不算：要看這種變化，就用 `region` 框住輸入欄。變化由顯示伺服器通知，畫面不動時等待不耗資源。
- Agent API 操作桌面的權限跟 VNC viewer 一樣。只要其他機器連得到這個 port，或你會用同一個瀏覽器逛其他網站，就要設 `WEB_PASSWORD`。來自其他網站的請求會被拒絕。設 `AGENT_API=false` 可以關掉 agent API。

MCP 也有執行指令、讀寫檔案和剪貼簿的工具，agent 不必在終端機裡打字再從截圖讀結果：

- `exec`（`command`、`timeout_ms`，預設 30000，最多 600000）：以桌面使用者身分在他的家目錄用 `sh -c` 執行，帶著桌面的 `DISPLAY` 或 `WAYLAND_DISPLAY`、`XDG_RUNTIME_DIR` 和 session bus，所以 `xdotool`、`wlr-randr`、`notify-send` 都碰得到桌面。回傳 exit code、stdout 和 stderr，各自超過 64 KiB 的部分會截掉並註明。逾時會砍掉整個 process group。留在背景的程式不會等它的輸出：開視窗請用 `mousepad >/dev/null 2>&1 &`。
- `read_file`（`path`、`encoding`）和 `write_file`（`path`、`content`、`encoding`）：桌面使用者家目錄裡的檔案，最大 8 MiB。相對路徑從家目錄算起。`encoding` 是 `text`（UTF-8，預設）或給二進位檔用的 `base64`。家目錄以外的路徑會被拒絕，透過 symlink 也一樣。寫出的檔案屬於桌面使用者，缺少的目錄會自動建立。
- `clipboard_get` 和 `clipboard_set`（`text`）：以文字讀寫桌面剪貼簿，每個桌面版本都支援。這裡設定的文字也會送到正在看桌面的瀏覽器。

`exec` 能做的事跟桌面自己的終端機一樣。`AGENT_API=false` 會連同其他 agent API 一起關掉這些工具。

使用者暫停 agent 時，`exec`、`write_file`、`clipboard_set` 會跟輸入工具一樣收到「Paused by the user」錯誤；`read_file` 和 `clipboard_get` 照常可用。

### 看著 agent 操作、隨時暫停

Agent 操作時，網頁會畫出它的游標，標著「Agent」，點擊的位置會有一圈漣漪，dock 會顯示「Agent working」和最後一個動作。輸入的文字只顯示字數，不顯示內容。

按 dock 上的「Pause agent」可以暫停所有 agent，不必關掉它們的 session。暫停期間，`/api/input`、`/api/type` 和 MCP 的輸入工具都會回 `423 Locked` 和「Paused by the user」；MCP client 會收到模型讀得懂的工具錯誤。截圖和視窗清單照常運作，agent 可以看到你做了什麼。按「Resume」讓它繼續。想要一動手就暫停，可以在 dock 設定打開「Pause agent when I take over」：在桌面上移動滑鼠、點擊、捲動或打字，會暫停 30 秒內有動作的 agent。

`GET /api/state` 會回報 `agentPaused`，最後一個動作放在 `agentAction`。Script 可以用 `POST /api/agent/pause` 送 `{"paused": true}` 來暫停。Browser API 不受暫停影響。

### 誰在控制桌面

桌面有三種控制模式：

| 模式 | 你 | Agent |
|------|-----|--------|
| `person` | 完全控制 | 輸入一律回 `423 Locked`；截圖、視窗清單和讀取照常可用 |
| `agent` | 在旁觀看；你在桌面上第一次移動滑鼠、點擊、捲動或按鍵，就立刻切到 `person` | 完全控制 |
| `shared` | 完全控制 | 完全控制，這是預設值 |

`CONTROL` 設定啟動時的模式。`person` 就是暫停：「Pause agent」切到 `person`，「Resume」回到暫停前的模式。`GET /api/control` 讀取模式，`PUT /api/control` 送 `{"mode": "agent"}` 設定模式，跟其他 API 一樣受網頁密碼保護；`/api/state` 以 `control` 回報。沒有對應的 MCP 工具，agent 沒辦法把控制權交給自己。

動作錄製功能合併後，`agent` 模式下會強制錄下 agent 的輸入；頂端列的錄製燈號會顯示。

### 頂端列

給嵌入 DeskDuet 的頁面，或想一直看到控制模式的人，網頁用戶端可以在上方顯示一條頂端列取代 dock。只有網址帶 `?bar=` 或設了 `TOP_BAR` 才會出現，其他人看到的還是 dock。頂端列一定會顯示控制模式、每個模式一鍵切換的按鈕，以及錄製燈號。其他項目用逗號列出：

| 項目 | 顯示 |
|------|------|
| `action` | agent 最後一個動作 |
| `pause` | Pause agent 與 Resume |
| `activity` | 錄下的動作，動作錄製功能合併後才有 |
| `clipboard` | 桌面的剪貼簿文字 |
| `fullscreen` | 全螢幕 |
| `logout` | 登出，設了 `WEB_PASSWORD` 才顯示 |

例如 `http://localhost:6080/?bar=action,clipboard,logout`，或用 `-e TOP_BAR=action,logout` 套用到每個頁面；網址優先。`?bar=none` 頂端列和 dock 都不顯示，給用 API 自己做控制介面的頁面使用。

放在 `<iframe>` 裡時頂端列會變精簡，外層頁面可以用 `postMessage` 讀取和切換模式：

```html
<iframe id="desk" src="https://desk.example.com/?bar=action"
        allow="clipboard-read; clipboard-write; fullscreen"
        style="width: 100%; height: 720px; border: 0"></iframe>
<script>
  const desk = document.getElementById('desk');
  const origin = 'https://desk.example.com';
  window.addEventListener('message', (e) => {
    if (e.origin === origin && e.data.type === 'deskduet:state') {
      console.log('control:', e.data.control, 'recording:', e.data.recording);
    }
  });
  desk.addEventListener('load', () => {
    desk.contentWindow.postMessage({ type: 'deskduet:get' }, origin);
  });
  function giveToAgent() {
    desk.contentWindow.postMessage({ type: 'deskduet:control', mode: 'agent' }, origin);
  }
</script>
```

`deskduet:get` 詢問目前狀態，`deskduet:control` 切換模式。回覆和之後每次變化都以 `{"type": "deskduet:state", "control", "agentPaused", "recording", "agentAction"}` 送出，而且只送給外層頁面最後一則訊息的 origin。設了 `WEB_PASSWORD` 時登入 cookie 是 `SameSite=Strict`，外層頁面必須跟 DeskDuet 同一個 site，例如放在同一個 reverse proxy 後面。

### Browser API

桌面上的 Chromium 也會開放 [Chrome DevTools Protocol](https://chromedevtools.github.io/devtools-protocol/)（CDP），透過 web port 的 `/api/browser` 連線。瀏覽器工具就能用網頁結構和元素參照操作，不用靠像素，操作的也是使用者正在看的那個視窗。有三種用法：

| | 適合 | 網頁密碼 |
|---|---|---|
| [Playwright MCP](https://github.com/microsoft/playwright-mcp) | 支援 MCP 的 agent，例如 Claude Code | `Authorization` header |
| [agent-browser](https://github.com/vercel-labs/agent-browser) CLI | 只有 shell 的 agent：script、`claude -p`、Codex | WebSocket URL 帶 `token` |
| 直接用 CDP | 自己寫程式，例如 Playwright、Puppeteer | `Authorization` header |

Playwright MCP 在桌面自己的 MCP server 之外，再給 agent 一組瀏覽器工具。它的回應會附上頁面 snapshot，比較佔 context：

```shell
claude mcp add browser -- npx @playwright/mcp@latest \
  --cdp-endpoint http://localhost:6080/api/browser \
  --cdp-header "Authorization: Bearer secret"
```

agent-browser 是 shell 指令，任何 agent 都能跑，snapshot 也是 agent 需要時才拿。它不能帶 header，`http://` 位址的路徑也會被丟掉，所以要給完整的 WebSocket URL，密碼放在 `token`：

```shell
WS=$(curl -s -H 'Authorization: Bearer secret' \
  http://localhost:6080/api/browser/json/version | jq -r .webSocketDebuggerUrl)
agent-browser --cdp "$WS?token=secret" open https://example.com
agent-browser snapshot
```

沒設 `WEB_PASSWORD` 時，`agent-browser --cdp http://localhost:6080` 就夠了。這時 port 只開給本機：`-p 127.0.0.1:6080:80`。

自己寫的程式就跟連一般 Chromium 一樣：

```js
const browser = await chromium.connectOverCDP('http://localhost:6080/api/browser', {
  headers: { Authorization: 'Bearer secret' },
});
```

- Chromium 沒開時，第一個請求會在桌面上把它開起來。如果已經開著一個用別的方式啟動的 Chromium，請求會回 503，把它關掉再試一次。
- Chromium 只在容器內的 127.0.0.1:9222 監聽，agent 透過 web port 加上網頁密碼連進來。同樣的路徑也在根目錄提供（`/json/version`、`/devtools/...`），給會丟掉路徑的 client 用。
- `token` 只在這些路徑有效。密碼會留在 shell history 和 process 列表裡，client 能帶 header 時優先用 header。
- CDP 能控制整個瀏覽器，包括這個 profile 的 cookie 和已儲存的密碼。

### 保留瀏覽器登入狀態

Chromium 的 cookie 和登入狀態存在桌面使用者的家目錄，容器刪掉就沒了。要保留就把家目錄掛成 volume：root 是 `/root`，有設 `USER` 時是 `/home/<USER>`。

```shell
docker run -p 6080:80 -e WEB_PASSWORD=secret \
  -v deskduet-home:/root -v /dev/shm:/dev/shm ghcr.io/fcwu/deskduet
```

`docker stop` 時，`vncd` 會先透過 DevTools protocol 關閉 Chromium，讓它把 cookie 寫回磁碟。請用 `docker stop` 停容器，`docker kill` 會跳過這一步。

## 疑難排解

1. Chromium crash：給容器更多共享記憶體，`-v /dev/shm:/dev/shm` 或 `--shm-size 2g`，見 https://github.com/fcwu/deskduet/issues/112
2. `docker pull` 回 `manifest unknown`：tag 前面加 release 版本，例如 `7.0.0-ubuntu-26.04-xfce4`。
3. 登入時自動執行程式：放 `.desktop` 檔到桌面使用者的 `~/.config/autostart`，或用 [額外程式](#額外程式)。

## 授權

見 LICENSE 檔。
