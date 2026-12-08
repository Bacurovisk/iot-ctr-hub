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

const dpByCode = (dev, code) => dev.dps.find((d) => d.code === code);

// ---- Controles por tipo de aparelho ----

const FEED_STATE = { standby: "pronto", feeding: "servindo...", done: "serviu", fault: "com falha" };

/** Alimentador de pet (categoria cwwsq): servir porções, porção rápida, luz... */
function feederControls(dev, box) {
  // Código padrão da Tuya; alguns modelos usam outro nome com "feed".
  const manual =
    dpByCode(dev, "manual_feed") ||
    dev.dps.find((d) => d.kind === "Integer" && /feed/.test(d.code || "") && !/report|state|time|total/.test(d.code));
  const quick = dpByCode(dev, "quick_feed");
  if (!manual && !quick) return null;
  const parts = [];
  if (manual) {
    const v = manual.values || {};
    const min = Number.isFinite(v.min) ? v.min : 1;
    const max = Number.isFinite(v.max) ? v.max : 12;
    let input = box.querySelector("input.portions");
    if (!input) {
      input = document.createElement("input");
      input.type = "number";
      input.className = "portions";
      input.value = min;
      input.setAttribute("aria-label", "Porções");
    }
    input.min = min;
    input.max = max;
    const label = document.createElement("label");
    label.className = "inline";
    label.append("Porções ", input);
    const serve = document.createElement("button");
    serve.className = "primary";
    serve.textContent = "Servir";
    serve.addEventListener("click", () => {
      const n = Math.min(max, Math.max(min, parseInt(input.value, 10) || min));
      send(dev, manual.dp, n, serve, `Servindo ${n} ${n === 1 ? "porção" : "porções"}...`);
    });
    parts.push(label, serve);
  }
  if (quick) {
    const b = document.createElement("button");
    b.textContent = "Porção rápida";
    b.addEventListener("click", () => send(dev, quick.dp, true, b, "Servindo..."));
    parts.push(b);
  }
  for (const [code, text] of [["light", "Luz"], ["slow_feed", "Servir devagar"]]) {
    const d = dpByCode(dev, code);
    if (!d || typeof d.value !== "boolean") continue;
    const cb = document.createElement("input");
    cb.type = "checkbox";
    cb.checked = d.value;
    cb.addEventListener("change", () => send(dev, d.dp, cb.checked, cb));
    const l = document.createElement("label");
    l.className = "inline";
    l.append(cb, ` ${text}`);
    parts.push(l);
  }
  return parts;
}

// ---- Controle universal infravermelho ----

const IR_CATEGORIES = ["wnykq", "qt"];
const AC_TEMPS = Array.from({ length: 15 }, (_, i) => 16 + i);

function irControls(dev, box) {
  if (!IR_CATEGORIES.includes(dev.category)) return null;
  const existing = box.querySelector(".ir");
  if (existing) return [existing];
  const wrap = document.createElement("div");
  wrap.className = "ir";
  const load = document.createElement("button");
  load.textContent = "Mostrar controles";
  load.addEventListener("click", () => loadRemotes(dev, wrap, load));
  wrap.append(load);
  return [wrap];
}

async function loadRemotes(dev, wrap, btn) {
  btn.disabled = true;
  btn.textContent = "Carregando...";
  try {
    const remotes = await invoke("ir_remotes", { id: dev.id });
    if (!remotes.length) {
      const p = document.createElement("p");
      p.className = "hint";
      p.textContent = "Nenhum controle cadastrado. Adicione TV, ar etc. no app do celular.";
      wrap.replaceChildren(p);
      return;
    }
    wrap.replaceChildren(...remotes.map((r) => remoteBox(dev, r)));
  } catch (e) {
    btn.disabled = false;
    btn.textContent = "Mostrar controles";
    toast(`Erro: ${e}`);
  }
}

function remoteBox(dev, r) {
  const d = document.createElement("details");
  const sum = document.createElement("summary");
  sum.textContent = r.name || "Controle";
  const keys = document.createElement("div");
  keys.className = "keys";
  const press = async (btn, cmd, args, msg) => {
    btn.disabled = true;
    try {
      await invoke(cmd, { id: dev.id, remoteId: r.remote_id, ...args });
      toast(msg);
    } catch (e) {
      toast(`Erro: ${e}`);
    } finally {
      btn.disabled = false;
    }
  };
  if (r.air_conditioner) {
    for (const [label, value] of [["Ligar", 1], ["Desligar", 0]]) {
      const b = document.createElement("button");
      b.textContent = label;
      b.addEventListener("click", () => press(b, "ir_ac", { code: "power", value }, `${r.name}: ${label.toLowerCase()}`));
      keys.append(b);
    }
    const sel = document.createElement("select");
    sel.setAttribute("aria-label", "Temperatura");
    sel.append(new Option("Temperatura", ""), ...AC_TEMPS.map((t) => new Option(`${t} °C`, t)));
    sel.addEventListener("change", () => {
      if (!sel.value) return;
      press(sel, "ir_ac", { code: "temp", value: Number(sel.value) }, `${r.name}: ${sel.value} °C`);
    });
    keys.append(sel);
  } else {
    for (const k of r.keys) {
      const b = document.createElement("button");
      b.textContent = k.name;
      b.addEventListener("click", () =>
        press(b, "ir_send", { categoryId: r.category_id, key: k }, `${r.name}: ${k.name}`)
      );
      keys.append(b);
    }
    if (!r.keys.length) keys.textContent = "Sem teclas cadastradas.";
  }
  d.append(sum, keys);
  return d;
}

/** Texto curto de status para o tipo (vai no lugar de "online"). */
function statusText(dev) {
  const st = dpByCode(dev, "feed_state");
  const rep = dpByCode(dev, "feed_report");
  const bits = [];
  if (st && FEED_STATE[st.value]) bits.push(FEED_STATE[st.value]);
  if (rep && Number.isFinite(rep.value) && rep.value > 0) bits.push(`última: ${rep.value} porç.`);
  const bat = dpByCode(dev, "battery_percentage");
  if (bat && Number.isFinite(bat.value)) bits.push(`bateria ${bat.value}%`);
  return bits.join(" · ");
}

async function send(dev, dp, value, el, okMsg) {
  el.disabled = true;
  try {
    const confirmed = await invoke("set_dp", { id: dev.id, dp, value });
    toast(okMsg || (confirmed ? "Feito." : "Comando enviado, mas o aparelho não confirmou."));
  } catch (e) {
    toast(`Erro: ${e}`);
  } finally {
    el.disabled = false;
  }
}

function render(dev) {
  let card = cards.get(dev.id);
  if (!card) {
    card = tpl.content.firstElementChild.cloneNode(true);
    card.dataset.id = dev.id;
    const input = card.querySelector(".switch input");
    input.addEventListener("change", () => setPower(dev.id, input.checked, card));
    card.querySelector(".up").addEventListener("click", () => move(card, -1));
    card.querySelector(".down").addEventListener("click", () => move(card, 1));
    setupDrag(card);
    card.querySelector(".order").hidden = !organizing();
    card.draggable = organizing();
    cards.set(dev.id, card);
    list.appendChild(card);
  }
  card.classList.toggle("online", dev.connected);
  card.classList.toggle("offline", !dev.connected);
  card.querySelector(".name").textContent = dev.name;
  card.querySelector(".product").textContent = dev.product || "";

  const sw = card.querySelector(".switch");
  sw.hidden = !dev.switchable;
  const input = sw.querySelector("input");
  input.setAttribute("aria-label", `Liga/desliga ${dev.name}`);
  if (!card.classList.contains("busy")) input.checked = dev.on === true;
  input.disabled = !dev.connected;
  const extra = statusText(dev);
  card.querySelector(".state").textContent = !dev.connected
    ? "offline"
    : dev.on === true ? "ligado" : dev.on === false ? "desligado" : extra || "online";

  const box = card.querySelector(".controls");
  const controls = irControls(dev, box) || (dev.connected ? feederControls(dev, box) : null);
  box.hidden = !controls;
  // Não recria enquanto o usuário mexe nos controles.
  if (controls && !box.contains(document.activeElement) && !box.querySelector(".ir details"))
    box.replaceChildren(...controls);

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
    card.querySelector(".switch input").checked = !on;
  } finally {
    card.classList.remove("busy");
  }
}

async function load() {
  const o = await invoke("get_overview");
  document.getElementById("footer").textContent = `Arquivo: ${o.config_path}`;
  const err = document.getElementById("error");
  err.hidden = !o.error || o.devices.length > 0;
  document.getElementById("error-text").textContent = o.error || "";
  document.getElementById("empty").hidden = !!o.error || o.devices.length > 0;
  window.hub.devices = o.devices;
  // Tira os que saíram da lista e segue a ordem do backend.
  const ids = new Set(o.devices.map((d) => d.id));
  for (const [id, card] of cards) {
    if (!ids.has(id)) {
      card.remove();
      cards.delete(id);
    }
  }
  o.devices.forEach(render);
  if (!dragging) for (const d of o.devices) list.appendChild(cards.get(d.id));
}

// ---- Organizar a lista (arrastar ou setas; a ordem fica no devices.json) ----

const organize = document.getElementById("organize");
const organizing = () => organize.getAttribute("aria-pressed") === "true";
function setOrganizing(on) {
  organize.setAttribute("aria-pressed", on);
  organize.textContent = on ? "Concluir" : "Organizar lista";
  list.classList.toggle("organizing", on);
  for (const card of cards.values()) {
    card.querySelector(".order").hidden = !on;
    card.draggable = on;
  }
}
organize.addEventListener("click", () => setOrganizing(!organizing()));

let saveOrderTimer = null;
function saveOrder() {
  clearTimeout(saveOrderTimer);
  saveOrderTimer = setTimeout(() => {
    const ids = [...list.children].map((c) => c.dataset.id);
    invoke("set_order", { ids }).catch((e) => toast(`Erro ao salvar a ordem: ${e}`));
  }, 400);
}

function move(card, dir) {
  const other = dir < 0 ? card.previousElementSibling : card.nextElementSibling;
  if (!other) return;
  list.insertBefore(card, dir < 0 ? other : other.nextElementSibling);
  card.querySelector(dir < 0 ? ".up" : ".down").focus();
  saveOrder();
}

let dragging = null;
function setupDrag(card) {
  card.addEventListener("dragstart", (e) => {
    dragging = card;
    card.classList.add("dragging");
    e.dataTransfer.effectAllowed = "move";
  });
  card.addEventListener("dragend", () => {
    card.classList.remove("dragging");
    dragging = null;
    saveOrder();
  });
  card.addEventListener("dragover", (e) => {
    if (!dragging || dragging === card) return;
    e.preventDefault();
    const r = card.getBoundingClientRect();
    const after = e.clientY > r.top + r.height / 2;
    list.insertBefore(dragging, after ? card.nextElementSibling : card);
  });
}

// ---- Abas ----
for (const tab of document.querySelectorAll('[role="tab"]')) {
  tab.addEventListener("click", () => {
    for (const t of document.querySelectorAll('[role="tab"]')) {
      const on = t === tab;
      t.setAttribute("aria-selected", on);
      document.getElementById(t.getAttribute("aria-controls")).hidden = !on;
    }
    if (tab.id === "tab-scenes" && window.loadScenes) window.loadScenes();
  });
}

// ⟳: pede o status a todos e busca aparelhos novos nas contas salvas.
const reload = document.getElementById("reload");
reload.addEventListener("click", async () => {
  reload.disabled = true;
  for (const id of cards.keys()) invoke("refresh", { id }).catch(() => {});
  try {
    const rep = await invoke("sync_now");
    const parts = [];
    if (rep.added.length) parts.push(`novos: ${rep.added.join(", ")}`);
    if (rep.removed.length) parts.push(`removidos: ${rep.removed.join(", ")}`);
    if (parts.length) toast(`Lista atualizada (${parts.join("; ")})`);
  } catch (e) {
    toast(`Não consegui buscar na conta: ${e}`);
  } finally {
    reload.disabled = false;
  }
  await load();
  if (window.loadScenes && !document.getElementById("view-scenes").hidden) window.loadScenes();
});
document.getElementById("open-folder").addEventListener("click", () =>
  invoke("open_config_folder").catch((e) => toast(`Erro: ${e}`))
);

listen("device-update", (e) => render(e.payload));
listen("devices-reload", () => load());
window.hub.toast = toast;
load();
