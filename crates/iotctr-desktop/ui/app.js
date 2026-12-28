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

// ---- Informação curta ao lado do status ----

const num = (v, digits = 1) =>
  v.toLocaleString("pt-BR", { maximumFractionDigits: digits, useGrouping: false });

/** Valor real de um DP numérico (a Tuya manda inteiro + "scale": 2205 com scale 1 = 220,5). */
function scaled(d) {
  if (!d || !Number.isFinite(d.value)) return null;
  const scale = Number.isFinite(d.values?.scale) ? d.values.scale : 0;
  return d.value / 10 ** scale;
}

/** Tomadas com medição: corrente, potência e tensão. */
function plugMetrics(dev) {
  const parts = [];
  for (const [code, unit, digits] of [["cur_current", "mA", 0], ["cur_power", "W", 1], ["cur_voltage", "V", 1]]) {
    const v = scaled(dpByCode(dev, code));
    if (v !== null) parts.push(`${num(v, digits)} ${unit}`);
  }
  return parts.join(" · ");
}

const DAY = ["dom", "seg", "ter", "qua", "qui", "sex", "sáb"];
const hhmm = (d) => d.toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" });
function whenText(d) {
  const today = new Date();
  const days = Math.round((new Date(d).setHours(0, 0, 0, 0) - new Date(today).setHours(0, 0, 0, 0)) / 864e5);
  if (days === 0) return hhmm(d); // hoje: só a hora, para caber numa linha
  const day = days === 1 ? "amanhã" : days === -1 ? "ontem" : DAY[d.getDay()];
  return `${day} ${hhmm(d)}`;
}

const bcd = (b) => (b >> 4) * 10 + (b & 0x0f);
const isBcd = (b) => (b >> 4) < 10 && (b & 0x0f) < 10;

/**
 * Refeições da programação. Dois formatos conhecidos:
 * - hex com 4 bytes por refeição (ex.: F28-W): dias, hora e minuto em BCD, porções/ativa;
 * - base64 com 5 bytes (padrão Tuya): dias, hora, minuto, porções, ativa.
 */
function planMeals(txt) {
  if (typeof txt !== "string" || !txt) return [];
  if (/^[0-9a-f]+$/i.test(txt) && txt.length % 8 === 0) {
    const b = Uint8Array.from(txt.match(/../g), (h) => parseInt(h, 16));
    const meals = [];
    for (let i = 0; i + 4 <= b.length; i += 4) {
      if (!isBcd(b[i + 1]) || !isBcd(b[i + 2])) return [];
      meals.push({ days: b[i], h: bcd(b[i + 1]), m: bcd(b[i + 2]), on: b[i + 3] !== 0 });
    }
    return meals;
  }
  let b;
  try {
    b = Uint8Array.from(atob(txt), (c) => c.charCodeAt(0));
  } catch (_) {
    return [];
  }
  const meals = [];
  for (let i = 0; i + 5 <= b.length; i += 5) {
    meals.push({ days: b[i], h: b[i + 1], m: b[i + 2], on: b[i + 4] !== 0 });
  }
  return meals;
}

/** Próxima refeição programada. */
function nextMeal(planTxt) {
  const now = new Date();
  let best = null;
  for (const { days, h, m, on } of planMeals(planTxt)) {
    if (!on || h > 23 || m > 59) continue;
    for (let add = 0; add < 8; add++) {
      const t = new Date(now);
      t.setDate(now.getDate() + add);
      t.setHours(h, m, 0, 0);
      const bit = (t.getDay() + 6) % 7; // bit 0 = segunda
      if (t > now && (days === 0 || days === 0x7f || days & (1 << bit))) {
        if (!best || t < best) best = t;
        break;
      }
    }
  }
  return best;
}

/** Programação que o aparelho manda pela rede local (código meal_plan ou DP em hex). */
function localPlan(dev) {
  const named = dpByCode(dev, "meal_plan")?.value;
  if (typeof named === "string" && planMeals(named).length) return named;
  return dev.dps.find((d) => typeof d.value === "string" && /^[0-9a-f]+$/i.test(d.value) && planMeals(d.value).length)?.value;
}

/**
 * Horário do registro do alimentador. O firmware (modelo "CN") grava a hora local
 * do relógio como se fosse horário da China (UTC+8): 11:17 aqui vira 03:17 UTC.
 * Então lemos o relógio em UTC+8 e montamos essa mesma hora no fuso do PC.
 * Se isso der um horário no futuro, usa o valor como horário real.
 */
function feederTime(sec) {
  const cn = new Date((sec + 8 * 3600) * 1000);
  const wall = new Date(cn.getUTCFullYear(), cn.getUTCMonth(), cn.getUTCDate(), cn.getUTCHours(), cn.getUTCMinutes(), cn.getUTCSeconds());
  return wall.getTime() <= Date.now() + 60 * 1000 ? wall.getTime() : sec * 1000;
}

/** Última refeição que o aparelho manda pela rede local: {"value":1,"time":1796699837,...}. */
function localLastMeal(dev) {
  for (const d of dev.dps) {
    if (typeof d.value !== "string" || !d.value.startsWith("{")) continue;
    try {
      const j = JSON.parse(d.value);
      if (Number.isFinite(j.time) && j.time > 1e9) return { ms: feederTime(j.time), n: j.value };
    } catch (_) {}
  }
  return null;
}

// Histórico e programação vêm da nuvem (conta de desenvolvedor): o aparelho não
// guarda o horário da última refeição e não manda a programação pela rede local.
const feederCache = new Map(); // id -> { at, info, error, loading }
// Falha de rede (e não uma recusa da nuvem): vale tentar de novo sozinho.
const CLOUD_RETRY = 30 * 1000;
const cloudDown = (msg) => String(msg).includes("sem conexão com a nuvem");
const feederDown = (c) => !!c && [c.error, ...(c.info?.errors || [])].some((m) => m && cloudDown(m));
async function refreshFeeder(dev, force = false) {
  const c = feederCache.get(dev.id);
  if (c && (c.loading || (!force && Date.now() - c.at < 5 * 60 * 1000))) return;
  feederCache.set(dev.id, { ...c, loading: true });
  let entry;
  try {
    entry = { at: Date.now(), info: await invoke("feeder_info", { id: dev.id }) };
  } catch (e) {
    entry = { at: Date.now(), error: String(e) };
  }
  feederCache.set(dev.id, entry);
  if (feederDown(entry)) {
    setTimeout(() => {
      const now = window.hub.devices.find((d) => d.id === dev.id);
      if (now && feederCache.get(dev.id) === entry) refreshFeeder(now, true);
    }, CLOUD_RETRY);
  }
  const latest = window.hub.devices.find((d) => d.id === dev.id);
  if (latest) render(latest);
}

// Quando termina de servir, busca o histórico de novo (a nuvem leva alguns segundos).
const lastFeedState = new Map();
function watchFeeding(dev) {
  const st = dpByCode(dev, "feed_state")?.value ?? null;
  const prev = lastFeedState.get(dev.id) ?? null;
  if (st !== null) lastFeedState.set(dev.id, st);
  if (prev !== null && st !== prev && st !== "feeding") setTimeout(() => refreshFeeder(dev, true), 8000);
}

const isFeeder = (dev) => dev.category === "cwwsq" || !!dpByCode(dev, "manual_feed") || !!dpByCode(dev, "feed_state");

/** Há quanto tempo o aparelho está sem conexão; vazio se o app não viu a queda. */
function downFor(dev) {
  const h = dev.history[0];
  if (!dev.drops || !h || h.back_ms) return "";
  const min = Math.floor((Date.now() - h.at_ms) / 60000);
  if (min < 1) return " há menos de 1 min";
  return min < 60 ? ` há ${min} min` : ` há ${Math.floor(min / 60)} h ${min % 60} min`;
}

/**
 * Estado do alimentador. "standby" e "done" (feed_state) só dizem que ele não está
 * servindo, então nunca aparecem no lugar de uma falha de conexão.
 */
function feederState(dev) {
  if (!dev.connected) return dev.reconnecting ? "reconectando" : `sem conexão${downFor(dev)}`;
  const st = dpByCode(dev, "feed_state")?.value;
  return st === "feeding" ? "servindo" : st === "standby" || st === "done" ? "pronto" : "online";
}

// Avisos com significado conhecido. "pet_food_done" fica de fora: não está claro se é falha.
const FAULTS = {
  battery_low: "pilhas fracas",
  pet_food_shortages: "ração acabando",
  pet_food_run_out: "ração acabou",
  pet_food_jam: "ração presa",
};

/**
 * Avisos do alimentador. Cada bit do "fault" segue a ordem dos nomes que a Tuya manda na
 * especificação do modelo; sem essa lista não dá para saber o que o número quer dizer.
 */
function feederFaults(dev) {
  const d = dpByCode(dev, "fault");
  const labels = d?.values?.label;
  if (!dev.connected || !Array.isArray(labels) || !Number.isInteger(d.value)) return [];
  return labels.filter((_, i) => (d.value >> i) & 1).map((l) => FAULTS[l]).filter(Boolean);
}

/** Linha extra do cartão do alimentador: avisos ou, sem conexão, o que se sabe da programação. */
function feederNote(dev) {
  if (!isFeeder(dev)) return "";
  if (!dev.connected && !dev.reconnecting)
    return "A programação fica gravada no aparelho. Sem conexão, o app não sabe se ele serviu.";
  const f = feederFaults(dev).join(", ");
  return f && `Aviso: ${f}`;
}

function feederStatus(dev) {
  if (!isFeeder(dev)) return "";
  const up = dev.connected || dev.reconnecting;
  const bits = [];
  const bat = dpByCode(dev, "battery_percentage");
  if (up && bat && Number.isFinite(bat.value)) bits.push(`bateria ${bat.value}%`);
  // Rede local primeiro; a nuvem só se o aparelho não mandar esses dados.
  let last = localLastMeal(dev);
  let plan = localPlan(dev);
  if (!last || !plan) {
    watchFeeding(dev);
    refreshFeeder(dev);
    const info = feederCache.get(dev.id)?.info;
    if (!last && info?.last_ms) last = { ms: info.last_ms, n: info.last_portions };
    if (!plan) plan = info?.meal_plan;
  }
  if (last) bits.push(`última ${up ? "" : "conhecida "}${whenText(new Date(last.ms))}`);
  const next = nextMeal(plan);
  if (up && next) bits.push(`próxima ${whenText(next)}`);
  // Espaço fixo dentro de cada item: a linha só quebra entre um e outro.
  return bits.map((b) => b.replaceAll(" ", "\u00a0")).join(" · ");
}

const dropWhen = (ms) =>
  new Date(ms).toLocaleString("pt-BR", { day: "2-digit", month: "2-digit", hour: "2-digit", minute: "2-digit", second: "2-digit" });

/** Uma linha do histórico: quanto durou, por quê e o erro exato do sistema. */
function dropText(h, ongoing) {
  const s = Math.round((h.back_ms - h.at_ms) / 1000);
  const took = h.back_ms
    ? `voltou em ${s < 60 ? `${s} s` : s < 3600 ? `${Math.floor(s / 60)} min ${s % 60} s` : `${Math.floor(s / 3600)} h ${Math.floor((s % 3600) / 60)} min`}`
    : ongoing ? "ainda sem conexão" : "app fechado antes de voltar";
  const sleep = h.after_sleep ? " (o PC tinha acabado de voltar da suspensão)" : "";
  return `${took}: ${h.reason}${sleep}${h.error ? ` [${h.error}]` : ""}`;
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
  // Queda curta: o app já está reconectando, então os controles continuam valendo.
  const up = dev.connected || dev.reconnecting;
  card.classList.toggle("reconnecting", dev.reconnecting);
  card.classList.toggle("offline", !up);
  card.classList.toggle("feeder", isFeeder(dev));
  card.querySelector(".name").textContent = dev.name;
  card.classList.toggle("off", dev.switchable && dev.on !== true);
  // O alimentador mostra o histórico da nuvem mesmo sem conexão local.
  card.querySelector(".extra").textContent = up ? plugMetrics(dev) || feederStatus(dev) : feederStatus(dev);

  const sw = card.querySelector(".switch");
  sw.hidden = !dev.switchable;
  const input = sw.querySelector("input");
  input.setAttribute("aria-label", `Liga/desliga ${dev.name}`);
  if (!card.classList.contains("busy")) input.checked = dev.on === true;
  input.disabled = !up;
  const note = card.querySelector(".note");
  note.textContent = feederNote(dev);
  note.hidden = !note.textContent;
  card.querySelector(".state").textContent = isFeeder(dev)
    ? feederState(dev)
    : !up ? "offline"
    : dev.reconnecting ? "reconectando"
    : dev.on === true ? "ligado" : dev.on === false ? "desligado" : "online";

  const box = card.querySelector(".controls");
  const controls = irControls(dev, box) || (up ? feederControls(dev, box) : null);
  box.hidden = !controls;
  // Não recria enquanto o usuário mexe nos controles.
  if (controls && !box.contains(document.activeElement) && !box.querySelector(".ir details"))
    box.replaceChildren(...controls);

  const row = (label, value) => {
    const tr = document.createElement("tr");
    const a = document.createElement("td");
    a.textContent = label;
    const b = document.createElement("td");
    b.textContent = value;
    tr.append(a, b);
    return tr;
  };
  card.querySelector(".dps").replaceChildren(
    ...(dev.product ? [row("Modelo", dev.product)] : []),
    ...(dev.category ? [row("Categoria", dev.category)] : []),
    row("ID", dev.id),
    ...(!dev.connected && dev.failure ? [row("Sem conexão", dev.failure)] : []),
    ...(dev.drops ? [row("Quedas (desde que o app abriu ou o histórico foi limpo)", dev.drops)] : []),
    ...dev.history.map((h, i) => row(`Queda de ${dropWhen(h.at_ms)}`, dropText(h, i === 0 && !dev.connected))),
    ...(() => {
      const c = feederCache.get(dev.id);
      if (c?.error) return [row("Nuvem", c.error)];
      return [
        ...(c?.info?.meal_plan ? [row("meal_plan (nuvem)", c.info.meal_plan)] : []),
        ...(c?.info?.errors || []).map((e) => row("Nuvem", e)),
      ];
    })(),
    ...dev.dps
      .filter((d) => d.value !== null)
      .map((d) => row(d.code ? `${d.code} (DP ${d.dp})` : `DP ${d.dp}`, fmt(d.value)))
  );
}

// O "há N min" do alimentador anda mesmo sem evento novo.
setInterval(() => {
  for (const d of window.hub.devices) if (isFeeder(d) && !d.connected) render(d);
}, 30 * 1000);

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
  organize.textContent = on ? "Concluir" : "Organizar";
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
  for (const [id, c] of feederCache) if (feederDown(c) && !c.loading) feederCache.delete(id);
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

listen("device-update", (e) => {
  const i = window.hub.devices.findIndex((d) => d.id === e.payload.id);
  if (i >= 0) window.hub.devices[i] = e.payload; // quem redesenha depois usa o estado atual
  render(e.payload);
});
listen("devices-reload", () => load());
window.hub.toast = toast;
window.hub.load = load;
window.hub.cloudDown = cloudDown;
window.hub.CLOUD_RETRY = CLOUD_RETRY;
load();
