// Interface do app IoT Ctr Hub. Fala com o backend Rust por comandos e eventos do Tauri.
const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

const list = document.getElementById("list");
const tpl = document.getElementById("card");
const cards = new Map(); // id -> elemento

window.hub = { devices: [] };

function toast(msg) {
  let el = document.getElementById("toast");
  if (!el) {
    el = document.createElement("div");
    el.id = "toast";
    el.setAttribute("role", "status");
    document.body.appendChild(el);
  }
  el.textContent = msg;
  el.hidden = false;
  clearTimeout(el._t);
  el._t = setTimeout(() => (el.hidden = true), 4000);
}

function fmt(v) {
  if (v === true) return "sim";
  if (v === false) return "não";
  if (v === "") return "—";
  return typeof v === "string" ? v : JSON.stringify(v);
}

function render(dev) {
  let card = cards.get(dev.id);
  if (!card) {
    card = tpl.content.firstElementChild.cloneNode(true);
    const input = card.querySelector("input");
    input.addEventListener("change", () => setPower(dev.id, input.checked, card));
    cards.set(dev.id, card);
    list.appendChild(card);
  }
  card.classList.toggle("online", dev.connected);
  card.classList.toggle("offline", !dev.connected);
  card.querySelector(".name").textContent = dev.name;
  card.querySelector(".product").textContent = dev.product || "";
  const input = card.querySelector("input");
  input.setAttribute("aria-label", `Liga/desliga ${dev.name}`);
  if (!card.classList.contains("busy")) input.checked = dev.on === true;
  input.disabled = !dev.connected;
  card.querySelector(".state").textContent = !dev.connected
    ? "offline"
    : dev.on === true ? "ligado" : dev.on === false ? "desligado" : "online";

  const table = card.querySelector(".dps");
  table.replaceChildren(
    ...dev.dps.map((d) => {
      const tr = document.createElement("tr");
      const a = document.createElement("td");
      a.textContent = d.code ? `${d.code} (DP ${d.dp})` : `DP ${d.dp}`;
      const b = document.createElement("td");
      b.textContent = fmt(d.value);
      tr.append(a, b);
      return tr;
    })
  );
}

async function setPower(id, on, card) {
  card.classList.add("busy");
  try {
    const confirmed = await invoke("set_power", { id, on });
    if (!confirmed) toast("Comando enviado, mas o aparelho não confirmou.");
  } catch (e) {
    toast(`Erro: ${e}`);
    card.querySelector("input").checked = !on;
  } finally {
    card.classList.remove("busy");
  }
}

async function load() {
  const o = await invoke("get_overview");
  document.getElementById("footer").textContent = `Arquivo: ${o.config_path}`;
  const err = document.getElementById("error");
  err.hidden = !o.error;
  document.getElementById("error-text").textContent = o.error || "";
  document.getElementById("empty").hidden = !!o.error || o.devices.length > 0;
  window.hub.devices = o.devices;
  o.devices.forEach(render);
}

// Abas
for (const tab of document.querySelectorAll('[role="tab"]')) {
  tab.addEventListener("click", () => {
    for (const t of document.querySelectorAll('[role="tab"]')) {
      const on = t === tab;
      t.setAttribute("aria-selected", on);
      document.getElementById(t.getAttribute("aria-controls")).hidden = !on;
    }
    if (tab.id === "tab-routines" && window.loadRoutines) window.loadRoutines();
  });
}

document.getElementById("reload").addEventListener("click", async () => {
  for (const id of cards.keys()) invoke("refresh", { id }).catch(() => {});
  await load();
  if (window.loadRoutines) window.loadRoutines();
});
document.getElementById("open-folder").addEventListener("click", () =>
  invoke("open_config_folder").catch((e) => toast(`Erro: ${e}`))
);

listen("device-update", (e) => render(e.payload));
listen("devices-reload", () => load());
window.hub.toast = toast;
load();
