const DEFAULT_PORT = 47890;

async function getConfig() {
  const res = await chrome.storage.local.get(["mxPort", "mxToken"]);
  return {
    port: res.mxPort || DEFAULT_PORT,
    token: res.mxToken || "",
  };
}

async function sendUrlToMultronX(url, filename = null) {
  const { port, token } = await getConfig();
  if (!token) {
    throw new Error("Pairing token not set. Open Multron X -> Browser Integration and paste the token in Extension Options.");
  }
  const res = await fetch(`http://127.0.0.1:${port}/api/v1/downloads`, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      Authorization: `Bearer ${token}`,
    },
    body: JSON.stringify({ url, filename, priority: 2 }),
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

chrome.runtime.onInstalled.addListener(() => {
  chrome.contextMenus.create({
    id: "mx-download-link",
    title: "Download with Multron X",
    contexts: ["link", "video", "audio", "image"],
  });
});

chrome.contextMenus.onClicked.addListener(async (info) => {
  const targetUrl = info.linkUrl || info.srcUrl;
  if (!targetUrl) return;
  try {
    await sendUrlToMultronX(targetUrl);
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
