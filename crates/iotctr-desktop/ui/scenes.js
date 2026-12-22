// Aba Cenas: cenas ("toque para executar") e automações do app Smart Life / Tuya Smart.
// Elas rodam na nuvem da Tuya; aqui dá para executar cenas e ativar/pausar automações.
(() => {
  const { invoke } = window.__TAURI__.core;
  const toast = (m) => window.hub.toast(m);
  const list = document.getElementById("scenes");
  const empty = document.getElementById("scenes-empty");
  const tpl = document.getElementById("scene-card");
  let loading = false;
  let retry = null;

  // ---- Ordem (guardada só neste PC) ----
  const ORDER_KEY = "iotctr.sceneOrder";
  const savedOrder = () => {
    try {
      return JSON.parse(localStorage.getItem(ORDER_KEY)) || [];
    } catch (_) {
      return [];
    }
  };
  const saveOrder = () =>
    localStorage.setItem(ORDER_KEY, JSON.stringify([...list.querySelectorAll(".scene")].map((c) => c.dataset.id)));

  const organize = document.getElementById("organize-scenes");
  const organizing = () => organize.getAttribute("aria-pressed") === "true";
  function setOrganizing(on) {
    organize.setAttribute("aria-pressed", on);
    organize.textContent = on ? "Concluir" : "Organizar";
    list.classList.toggle("organizing", on);
    for (const c of list.querySelectorAll(".scene")) {
      c.querySelector(".order").hidden = !on;
      c.draggable = on;
    }
  }
  organize.addEventListener("click", () => setOrganizing(!organizing()));

  function move(el, dir) {
    const other = dir < 0 ? el.previousElementSibling : el.nextElementSibling;
    if (!other || !other.classList.contains("scene")) return;
    list.insertBefore(el, dir < 0 ? other : other.nextElementSibling);
    el.querySelector(dir < 0 ? ".up" : ".down").focus();
    saveOrder();
  }

  let dragging = null;
  function setupDrag(el) {
    el.addEventListener("dragstart", (e) => {
      dragging = el;
      el.classList.add("dragging");
      e.dataTransfer.effectAllowed = "move";
    });
    el.addEventListener("dragend", () => {
      el.classList.remove("dragging");
      dragging = null;
      saveOrder();
    });
    el.addEventListener("dragover", (e) => {
      if (!dragging || dragging === el) return;
      e.preventDefault();
      const r = el.getBoundingClientRect();
      list.insertBefore(dragging, e.clientY > r.top + r.height / 2 ? el.nextElementSibling : el);
    });
  }

  function card(s, source) {
    const el = tpl.content.firstElementChild.cloneNode(true);
    el.dataset.id = s.id;
    el.querySelector(".up").addEventListener("click", () => move(el, -1));
    el.querySelector(".down").addEventListener("click", () => move(el, 1));
    el.querySelector(".order").hidden = !organizing();
    el.draggable = organizing();
    setupDrag(el);
    el.querySelector(".name").textContent = s.name || "(sem nome)";
    const auto = s.kind === "automation";
    el.querySelector(".kind").textContent = auto
      ? s.enabled ? "Automação · ativa" : "Automação · pausada"
      : "Cena · toque para executar";
    el.classList.toggle("paused", auto && !s.enabled);
    if (auto) {
      const sw = el.querySelector(".switch");
      sw.hidden = false;
      const input = sw.querySelector("input");
      input.checked = s.enabled;
      input.setAttribute("aria-label", `Ativar ${s.name}`);
      input.addEventListener("change", async () => {
        input.disabled = true;
        try {
          await invoke("scene_set_enabled", { homeId: s.home_id, id: s.id, on: input.checked });
          s.enabled = input.checked;
          el.querySelector(".kind").textContent = s.enabled ? "Automação · ativa" : "Automação · pausada";
          el.classList.toggle("paused", !s.enabled);
        } catch (e) {
          input.checked = !input.checked;
          toast(`Erro: ${e}`);
        } finally {
          input.disabled = false;
        }
      });
    } else {
      const run = el.querySelector(".run");
      run.hidden = false;
      run.addEventListener("click", async () => {
        run.disabled = true;
        try {
          await invoke("scene_run", { source, homeId: s.home_id, id: s.id });
          toast(`"${s.name}" executada`);
        } catch (e) {
          toast(`Erro: ${e}`);
        } finally {
          run.disabled = false;
        }
      });
    }
    return el;
  }

  window.loadScenes = async () => {
    if (loading) return;
    loading = true;
    clearTimeout(retry);
    empty.hidden = false;
    empty.textContent = "Carregando as cenas da conta...";
    try {
      const v = await invoke("scenes_list");
      // Ordem salva primeiro; as que não estão nela (novas) vão no fim, cenas antes de automações.
      const order = savedOrder();
      const pos = (s) => {
        const i = order.indexOf(s.id);
        return i < 0 ? Infinity : i;
      };
      const scenes = v.scenes.slice().sort((a, b) =>
        pos(a) !== pos(b)
          ? pos(a) - pos(b)
          : a.kind === b.kind ? a.name.localeCompare(b.name) : a.kind === "scene" ? -1 : 1
      );
      list.replaceChildren(...scenes.map((s) => card(s, v.source)));
      empty.hidden = scenes.length > 0;
      empty.textContent = "Nenhuma cena ou automação na conta. Crie no app do celular (aba Cenas).";
      if (v.source === "qr" && scenes.length) {
        const p = document.createElement("p");
        p.className = "hint center";
        p.textContent =
          "Pelo login por QR a Tuya só mostra as cenas. Para ver e pausar automações, salve o Access Secret da conta de desenvolvedor (botão Conta).";
        list.append(p);
      }
    } catch (e) {
      list.replaceChildren();
      empty.hidden = false;
      empty.textContent = `Não consegui carregar as cenas: ${e}`;
      if (window.hub.cloudDown(e)) {
        empty.textContent += ". Tentando de novo sozinho...";
        retry = setTimeout(() => {
          if (!document.getElementById("view-scenes").hidden) window.loadScenes();
        }, window.hub.CLOUD_RETRY);
      }
    } finally {
      loading = false;
    }
  };
})();
