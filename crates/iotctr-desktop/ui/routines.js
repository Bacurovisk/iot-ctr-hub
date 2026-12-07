// Aba de rotinas: lista, ativa/pausa, executa, cria e edita (routines.json).
(() => {
  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;
  const toast = (m) => window.hub.toast(m);

  const DAYS = [["seg", "Seg"], ["ter", "Ter"], ["qua", "Qua"], ["qui", "Qui"], ["sex", "Sex"], ["sab", "Sáb"], ["dom", "Dom"]];
  const DO_LABEL = { on: "Ligar", off: "Desligar", toggle: "Inverter" };

  let state = { file: { routines: [] }, views: [], running: false };
  let editing = null; // id da rotina em edição, ou null para nova

  const list = document.getElementById("routines");
  const tpl = document.getElementById("routine-card");
  const dialog = document.getElementById("editor");
  const form = document.getElementById("routine-form");
  const rows = document.getElementById("action-rows");

  // Dias da semana no formulário
  const daysBox = form.querySelector(".days");
  for (const [v, label] of DAYS) {
    const l = document.createElement("label");
    l.innerHTML = `<input type="checkbox" name="day" value="${v}"> ${label}`;
    daysBox.appendChild(l);
  }

  function deviceNames() {
    return window.hub.devices.map((d) => d.name);
  }

  function fillDeviceSelect(sel, value) {
    const names = deviceNames();
    if (value && !names.includes(value)) names.unshift(value);
    sel.replaceChildren(...names.map((n) => new Option(n, n, false, n === value)));
  }

  async function save(file) {
    state = await invoke("save_routines", { file });
    render();
  }

  function render() {
    const views = new Map(state.views.map((v) => [v.id, v]));
    document.getElementById("routines-empty").hidden = state.file.routines.length > 0;
    list.replaceChildren(
      ...state.file.routines.map((r) => {
        const card = tpl.content.firstElementChild.cloneNode(true);
        const v = views.get(r.id) || {};
        card.classList.toggle("paused", !r.enabled);
        card.querySelector(".name").textContent = r.name;
        card.querySelector(".desc").textContent = v.description || "";
        card.querySelector(".next").textContent = r.enabled
          ? v.next ? `Próxima: ${v.next}` : "Sem próxima execução"
          : "Pausada";
        const sw = card.querySelector("input");
        sw.checked = r.enabled;
        sw.setAttribute("aria-label", `Ativar ${r.name}`);
        sw.addEventListener("change", () => {
          const file = structuredClone(state.file);
          file.routines.find((x) => x.id === r.id).enabled = sw.checked;
          save(file).catch((e) => { toast(`Erro: ${e}`); sw.checked = !sw.checked; });
        });
        card.querySelector(".run").addEventListener("click", async () => {
          try {
            const errors = await invoke("run_routine", { id: r.id });
            toast(errors.length ? `Erros: ${errors.join("; ")}` : `"${r.name}" executada`);
          } catch (e) { toast(`Erro: ${e}`); }
        });
        card.querySelector(".edit").addEventListener("click", () => openEditor(r));
        card.querySelector(".delete").addEventListener("click", () => {
          if (!card.dataset.confirm) {
            card.dataset.confirm = "1";
            card.querySelector(".delete").textContent = "Confirmar exclusão";
            return;
          }
          const file = structuredClone(state.file);
          file.routines = file.routines.filter((x) => x.id !== r.id);
          save(file).catch((e) => toast(`Erro: ${e}`));
        });
        return card;
      })
    );
    const loc = state.file.location;
    document.getElementById("lat").value = loc ? loc.lat : "";
    document.getElementById("lon").value = loc ? loc.lon : "";
  }

  function addActionRow(action = { device: deviceNames()[0], do: "off" }) {
    const row = document.createElement("div");
    row.className = "action-row";
    if (!DO_LABEL[action.do]) {
      // Ação "set" criada à mão no JSON: mantém como está.
      row.dataset.raw = JSON.stringify(action);
      row.innerHTML = `<span class="hint"></span><span></span><button type="button" aria-label="Remover">✕</button>`;
      row.querySelector("span").textContent = `${action.device}: DP ${action.dp} = ${JSON.stringify(action.value)}`;
    } else {
      row.innerHTML = `<select class="device-select" aria-label="Aparelho"></select>
        <select class="do" aria-label="Ação">${Object.entries(DO_LABEL).map(([v, l]) => `<option value="${v}">${l}</option>`).join("")}</select>
        <button type="button" aria-label="Remover">✕</button>`;
      fillDeviceSelect(row.querySelector(".device-select"), action.device);
      row.querySelector(".do").value = action.do;
    }
    row.querySelector("button").addEventListener("click", () => row.remove());
    rows.appendChild(row);
  }

  function showFor(type) {
    for (const el of form.querySelectorAll("[data-for]")) {
      el.hidden = !el.dataset.for.split(" ").includes(type);
    }
  }

  function openEditor(r) {
    editing = r ? r.id : null;
    document.getElementById("editor-title").textContent = r ? "Editar rotina" : "Nova rotina";
    document.getElementById("form-error").textContent = "";
    form.reset();
    rows.replaceChildren();
    const t = r ? r.trigger : { type: "time", at: "23:00", days: [] };
    form.name.value = r ? r.name : "";
    form.type.value = t.type;
    if (t.type === "time") form.at.value = t.at;
    if (t.type === "sun") { form.event.value = t.event; form.offset.value = t.offset_min || 0; }
    fillDeviceSelect(form["watch-device"], t.type === "on_for" ? t.device : deviceNames()[0]);
    if (t.type === "on_for") form.minutes.value = t.minutes;
    for (const cb of form.querySelectorAll('[name="day"]')) cb.checked = (t.days || []).includes(cb.value);
    (r && r.actions.length ? r.actions : [undefined]).forEach((a) => addActionRow(a));
    showFor(t.type);
    dialog.showModal();
    form.name.focus();
  }

  function readForm() {
    const type = form.type.value;
    const days = [...form.querySelectorAll('[name="day"]:checked')].map((c) => c.value);
    let trigger;
    if (type === "time") trigger = { type, at: form.at.value, days };
    else if (type === "sun") trigger = { type, event: form.event.value, offset_min: Number(form.offset.value) || 0, days };
    else trigger = { type, device: form["watch-device"].value, minutes: Number(form.minutes.value) };
    const actions = type === "on_for" ? [] : [...rows.children].map((row) =>
      row.dataset.raw ? JSON.parse(row.dataset.raw)
        : { device: row.querySelector(".device-select").value, do: row.querySelector(".do").value });
    const old = state.file.routines.find((x) => x.id === editing);
    return {
      id: editing || Date.now().toString(36),
      name: form.name.value.trim(),
      enabled: old ? old.enabled : true,
      trigger,
      actions,
    };
  }

  form.type.addEventListener("change", () => showFor(form.type.value));
  document.getElementById("add-action").addEventListener("click", () => addActionRow());
  document.getElementById("cancel").addEventListener("click", () => dialog.close());
  document.getElementById("new-routine").addEventListener("click", () => openEditor(null));

  form.addEventListener("submit", async (ev) => {
    ev.preventDefault();
    const r = readForm();
    const file = structuredClone(state.file);
    const i = file.routines.findIndex((x) => x.id === r.id);
    if (i >= 0) file.routines[i] = r; else file.routines.push(r);
    try {
      await save(file);
      dialog.close();
    } catch (e) {
      document.getElementById("form-error").textContent = String(e);
    }
  });

  document.getElementById("save-loc").addEventListener("click", async () => {
    const lat = parseFloat(document.getElementById("lat").value);
    const lon = parseFloat(document.getElementById("lon").value);
    const file = structuredClone(state.file);
    if (Number.isNaN(lat) || Number.isNaN(lon)) delete file.location;
    else file.location = { lat, lon };
    try { await save(file); toast("Localização salva"); } catch (e) { toast(`Erro: ${e}`); }
  });

  window.loadRoutines = async () => {
    state = await invoke("get_routines");
    render();
  };

  listen("routine-run", (e) => {
    const run = e.payload;
    toast(run.errors.length ? `Rotina "${run.routine_name}" com erros: ${run.errors.join("; ")}` : `Rotina "${run.routine_name}" executada`);
    window.loadRoutines();
  });
})();
