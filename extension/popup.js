const statusEl = document.getElementById("status");
const autoEl = document.getElementById("autoIntercept");

chrome.storage.local.get(["mxAutoIntercept"], (res) => {
  autoEl.checked = res.mxAutoIntercept !== false;
});

autoEl.addEventListener("change", () => {
  chrome.storage.local.set({ mxAutoIntercept: autoEl.checked });
});

chrome.runtime.sendMessage({ type: "MX_HEALTH" }, (res) => {
  if (res && res.ok) {
    statusEl.textContent = `Connected: ${res.data.app} v${res.data.version}`;
    statusEl.style.color = "#34d399";
  } else {
    statusEl.textContent = "Desktop app not reachable on 127.0.0.1";
    statusEl.style.color = "#fb7185";
  }
});

document.getElementById("sendCurrent").addEventListener("click", async () => {
  const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
  if (!tab?.url) return;
  chrome.runtime.sendMessage({ type: "MX_SEND_URL", url: tab.url }, (res) => {
    statusEl.textContent = res?.ok ? "Queued in Multron X!" : `Error: ${res?.error}`;
  });
});

document.getElementById("sendBatch").addEventListener("click", async () => {
  const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
  if (!tab?.id) return;
  chrome.tabs.sendMessage(tab.id, { type: "MX_SCAN_LINKS" }, (scan) => {
    const urls = scan?.urls || [];
    if (urls.length === 0) {
      statusEl.textContent = "No direct media/archive links found on page.";
      return;
    }
    chrome.runtime.sendMessage({ type: "MX_SEND_BATCH", urls }, (res) => {
      statusEl.textContent = res?.ok ? `Queued ${res.res.queued} links!` : `Error: ${res?.error}`;
    });
  });
});

document.getElementById("openOptions").addEventListener("click", () => {
  chrome.runtime.openOptionsPage();
});
