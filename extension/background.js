const DEFAULT_PORT = 47890;

const CLOUD_HOSTS = [
  "googleusercontent.com",
  "drive.google.com",
  "docs.google.com",
  "wetransfer.com",
  "we.tl",
  "sendgb.com",
  "mediafire.com",
  "dropbox.com",
  "dropboxusercontent.com",
  "gofile.io",
  "pixeldrain.com",
  "1drv.ms",
  "onedrive.live.com",
  "sharepoint.com",
];

const CAPTURE_EXT = /\.(zip|rar|7z|tar|gz|xz|exe|msi|iso|img|dmg|apk|mp4|mkv|webm|mp3|flac|wav|bin|pdf)(\?|$)/i;

async function getConfig() {
  const res = await chrome.storage.local.get(["mxPort", "mxToken", "mxAutoIntercept"]);
  return {
    port: res.mxPort || DEFAULT_PORT,
    token: res.mxToken || "",
    autoIntercept: res.mxAutoIntercept !== false,
  };
}

async function collectCookiesForUrl(url) {
  try {
    if (!chrome.cookies) return null;
    const cookies = await chrome.cookies.getAll({ url });
    if (!cookies || cookies.length === 0) return null;
    return cookies.map((c) => `${c.name}=${c.value}`).join("; ");
  } catch {
    return null;
  }
}

async function sendUrlToMultronX(url, filename = null, referer = null) {
  const { port, token } = await getConfig();
  if (!token) {
    throw new Error("Pairing token not set. Open Multron X -> Browser Integration and paste the token in Extension Options.");
  }
  const cookie = await collectCookiesForUrl(url);
  const headers = {};
  if (cookie) headers.cookie = cookie;
  if (referer) headers.referer = referer;

  const res = await fetch(`http://127.0.0.1:${port}/api/v1/downloads`, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      Authorization: `Bearer ${token}`,
    },
    body: JSON.stringify({
      url,
      filename,
      priority: 2,
      headers: Object.keys(headers).length ? headers : null,
    }),
  });
  const data = await res.json();
  if (!res.ok) throw new Error(data.error || `HTTP ${res.status}`);
  return data;
}

async function sendBatchToMultronX(urls) {
  const { port, token } = await getConfig();
  if (!token) throw new Error("Pairing token not configured in Extension Options.");
  const res = await fetch(`http://127.0.0.1:${port}/api/v1/downloads/batch`, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      Authorization: `Bearer ${token}`,
    },
    body: JSON.stringify({ urls, priority: 2 }),
  });
  const data = await res.json();
  if (!res.ok) throw new Error(data.error || `HTTP ${res.status}`);
  return data;
}

function shouldInterceptDownload(item) {
  const url = item.finalUrl || item.url || "";
  if (!url.startsWith("http://") && !url.startsWith("https://")) return false;
  if (url.startsWith("http://127.0.0.1") || url.startsWith("http://localhost")) return false;
  try {
    const host = new URL(url).hostname.toLowerCase();
    if (CLOUD_HOSTS.some((h) => host === h || host.endsWith("." + h))) return true;
  } catch {
    return false;
  }
  const name = item.filename || url;
  return CAPTURE_EXT.test(name);
}

chrome.downloads.onCreated.addListener(async (item) => {
  const { token, autoIntercept } = await getConfig();
  if (!token || !autoIntercept) return;
  if (!shouldInterceptDownload(item)) return;

  const targetUrl = item.finalUrl || item.url;
  let baseName = null;
  if (item.filename) {
    const parts = item.filename.split(/[/\\]/);
    baseName = parts[parts.length - 1] || null;
  }

  try {
    await chrome.downloads.cancel(item.id);
    await chrome.downloads.erase({ id: item.id });
  } catch {
    // Ignore if already finished
  }

  try {
    await sendUrlToMultronX(targetUrl, baseName, item.referrer || null);
  } catch (err) {
    console.error("Multron X auto-intercept failed:", err.message);
  }
});

chrome.runtime.onInstalled.addListener(() => {
  chrome.contextMenus.create({
    id: "mx-download-link",
    title: "Download with Multron X",
    contexts: ["link", "video", "audio", "image"],
  });
});

chrome.contextMenus.onClicked.addListener(async (info, tab) => {
  const targetUrl = info.linkUrl || info.srcUrl;
  if (!targetUrl) return;
  try {
    await sendUrlToMultronX(targetUrl, null, tab?.url || null);
  } catch (err) {
    console.error("Multron X send error:", err.message);
  }
});

chrome.runtime.onMessage.addListener((msg, _sender, sendResponse) => {
  if (msg.type === "MX_SEND_URL") {
    sendUrlToMultronX(msg.url, msg.filename || null)
      .then((res) => sendResponse({ ok: true, res }))
      .catch((err) => sendResponse({ ok: false, error: err.message }));
    return true;
  }
  if (msg.type === "MX_SEND_BATCH") {
    sendBatchToMultronX(msg.urls || [])
      .then((res) => sendResponse({ ok: true, res }))
      .catch((err) => sendResponse({ ok: false, error: err.message }));
    return true;
  }
  if (msg.type === "MX_HEALTH") {
    getConfig()
      .then(({ port }) => fetch(`http://127.0.0.1:${port}/health`))
      .then((r) => r.json())
      .then((data) => sendResponse({ ok: true, data }))
      .catch((err) => sendResponse({ ok: false, error: err.message }));
    return true;
  }
});
