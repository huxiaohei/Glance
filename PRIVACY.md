# Glance Collector 隐私政策 / Privacy Policy

最后更新 / Last updated: 2026-12-03

## 中文

Glance 收集器（以下简称“扩展”）是 Glance 本地看图工具的 Chrome / Edge 配套扩展，用来把你在网页上选中的图片交给本机运行的 Glance，收进你的本地素材库。

### 简短版

- 扩展不收集、不记录、不上传任何个人数据，不含统计、遥测、广告或第三方代码，也不向我们或任何第三方的服务器发送任何数据（我们没有服务器）。
- 扩展只在你主动操作时才取图：在图片上点右键选择收进 Glance、把图片拖到页面上的投放区、在“收集本页图片”弹层里点收集、在扩展弹层里点截图。平时不读取你的浏览记录，也不在后台扫描页面。
- 图片与相关信息只经浏览器的本机通道（Native Messaging）交给你电脑上的 Glance，由 Glance 存进你自己的素材库文件夹。

### 扩展会联网吗

扩展本身不访问我们的任何服务器，也不做任何统计。但为了把你选中的那张图片取下来，扩展会向这张图片自己所在的地址发出一次下载请求，这和浏览器显示这张图片时的请求是同一类：

- 扩展后台先用 `fetch` 请求该图片地址，并带上你浏览器里该网站的 cookie（`credentials: include`），这样需要登录才能看的图片也取得到；
- 该请求失败时，扩展会请当前网页里的脚本以页面自己的身份再取一次（同源 cookie，受网站的跨源规则限制）；
- `data:` 与 `blob:` 地址的图片不产生新的网络请求；
- 截图用浏览器的截图接口，不联网。

除此之外扩展不发起任何网络请求。你选的图片地址属于第三方网站，该网站能看到一次来自你浏览器的普通图片请求，与你直接打开这张图片的效果相同。

### 扩展发给 Glance 的内容

每次收集，扩展经本机通道向 Glance 发送：

- 图片的字节内容（或你截取的图像）；
- 来源信息：图片地址（仅 http / https）、图片所在网页的地址与标题；
- 你输入的标签，以及你选的目标位置（素材库编号与其中的相对文件夹）；
- 连接握手时：扩展版本、浏览器种类（Chrome 或 Edge）与界面语言。

Glance 把图片文件存进你选的素材库文件夹，把来源与标签写进该素材库下的标注文件，全部留在你的电脑上。扩展不会把这些内容发往任何服务器。

### 扩展保存在浏览器里的数据

扩展用浏览器的本地存储（`chrome.storage.local`）保存：Glance 最近一次的握手结果（Glance 版本号、素材库名称与编号、收集箱名称）、最近用过的收集目标（至多 3 个）、上次用的标签、最近一次连接失败的错误码。这些数据只存在你的浏览器配置里，不同步、不上传；卸载扩展即清除。

### 权限用途

| 权限 | 用途 |
| --- | --- |
| `contextMenus` | 在图片的右键菜单里加“收进 Glance”及最近目标、“选择其他位置…”。 |
| `nativeMessaging` | 通过浏览器的本机通道把图片与来源信息交给你电脑上的 Glance，并读取素材库列表以供选择目标。这是扩展唯一的对外通道，且只通向本机的 Glance。 |
| `storage` | 在浏览器本地保存上面“扩展保存在浏览器里的数据”所列的内容。 |
| `activeTab` | 你在扩展弹层里点截图时，对当前标签页截取可见区域、选区或整页（`captureVisibleTab`），并对该页执行你触发的操作。 |
| `scripting` | 在扩展装载之前就已打开的页面里补注入页面脚本，使右键收集、投放区与本页图片弹层不必刷新页面就能用。 |
| 所有网站访问（`<all_urls>`） | 其一，页面脚本要能在你浏览的任意网站上显示投放区、提示条与“收集本页图片”弹层，并读取页面里的图片列表（只在你打开“收集本页图片”弹层或扩展弹层时，后者只为显示本页图片张数）；其二，扩展后台要能向你选中的图片所在的任意网站请求这张图片（图片可能在任何域名上）。扩展不读取页面的其他内容，不上传页面内容。 |

### 我们不做的事

不出售或转让数据，不用于广告，不用于与收集图片无关的目的，不读取表单、密码或页面里的其他个人信息。

### 变更与联系

如本政策有变，会更新本页并改动“最后更新”日期。有问题请到项目的 Issues 页反馈：https://github.com/huxiaohei/Glance/issues

---

## English

Glance Collector (the "extension") is the Chrome / Edge companion of the Glance local image viewer. It hands images you choose on a web page to the Glance app running on your own computer, which saves them into your local library.

### In short

- The extension does not collect, record, or upload any personal data. It has no analytics, telemetry, advertising, or third-party code, and it sends nothing to us or to any third-party server (we run no server for it).
- It fetches an image only when you act: right-click an image and choose to collect it, drop an image on the drop zone shown on the page, click collect in the "Collect images on this page" dialog, or click a screenshot button in the extension popup. It does not read your browsing history and does not scan pages in the background.
- Images and related information go only through the browser's local Native Messaging channel to Glance on your computer, which stores them in your own library folder.

### Does the extension use the network?

The extension itself never contacts any server of ours and sends no statistics. However, to download the image you picked, it makes a request to that image's own address, the same kind of request your browser makes when displaying the image:

- the extension's background worker first requests the image URL with `fetch`, including your browser's cookies for that site (`credentials: include`) so images that need a login can be fetched;
- if that fails, it asks the script in the current page to fetch it again as the page itself (same-origin cookies, subject to the site's cross-origin rules);
- `data:` and `blob:` images cause no new network request;
- screenshots use the browser's capture API and need no network.

The extension makes no other network requests. The site hosting the image sees an ordinary image request from your browser.

### What the extension sends to Glance

For each collection the extension sends, over the local channel:

- the image bytes (or the screenshot you took);
- source information: the image URL (http / https only), and the URL and title of the page it came from;
- the tags you entered and the destination you chose (a library id and a relative folder in it);
- on connecting: the extension version, the browser type (Chrome or Edge), and the UI language.

Glance saves the image file into the library folder you chose and writes the source and tags into that library's annotation file, all on your computer. The extension does not send this to any server.

### What the extension stores in your browser

The extension uses local browser storage (`chrome.storage.local`) for: the last handshake result from Glance (Glance version, library names and ids, inbox name), recently used destinations (up to 3), the last tags you used, and the most recent connection error code. This data stays in your browser profile, is not synced or uploaded, and is removed when you uninstall the extension.

### Permissions

| Permission | Why it is needed |
| --- | --- |
| `contextMenus` | Adds "Collect to Glance", recent destinations and "Choose another location…" to the image context menu. |
| `nativeMessaging` | Hands images and source information to Glance on your computer, and reads the list of libraries so you can choose a destination. It is the extension's only outward channel and leads only to the local Glance app. |
| `storage` | Saves the data listed under "What the extension stores in your browser". |
| `activeTab` | When you click a screenshot button in the popup, captures the visible area, a selection, or the full page of the current tab (`captureVisibleTab`) and performs the action you triggered on it. |
| `scripting` | Injects the page script into tabs that were already open before the extension was installed, so the context-menu collection, drop zone, and page-images dialog work without reloading. |
| Access to all sites (`<all_urls>`) | First, the page script must show the drop zone, toasts, and the "Collect images on this page" dialog on any site you browse, and read the page's image list (only when you open that dialog or the extension popup, which shows how many images the page has). Second, the background worker must request the image you picked from whatever site hosts it. The extension does not read other page content and does not upload page content. |

### What we do not do

We do not sell or transfer data, use it for advertising, use it for anything unrelated to collecting images, or read forms, passwords, or other personal information on pages.

### Changes and contact

If this policy changes, this page and its "Last updated" date will be updated. Questions: please open an issue at https://github.com/huxiaohei/Glance/issues
