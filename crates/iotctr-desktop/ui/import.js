// "Conta": login por QR com a conta do Smart Life / Tuya Smart
// (padrão) ou importação pela conta de desenvolvedor da Tuya (alternativa).
(() => {
  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;
  const $ = (id) => document.getElementById(id);
  const dialog = $("importer");
  const result = $("import-result");
  const errorEl = $("import-error");
  const restart = $("import-restart");

  // ---- Modo (QR ou desenvolvedor) ----
  function setMode(mode) {
    $("mode-qr-btn").setAttribute("aria-pressed", mode === "qr");
    $("mode-dev-btn").setAttribute("aria-pressed", mode === "dev");
    $("mode-qr").hidden = mode !== "qr";
    $("mode-dev").hidden = mode !== "dev";
    errorEl.textContent = "";
    if (mode === "dev") loadDev();
  }
  $("mode-qr-btn").addEventListener("click", () => setMode("qr"));
  $("mode-dev-btn").addEventListener("click", () => setMode("dev"));

  function line(label, names) {
    if (!names || !names.length) return null;
    const p = document.createElement("p");
    const b = document.createElement("b");
    b.textContent = `${label}: `;
    p.append(b, names.join(", "));
    return p;
  }

  function showReport(rep) {
    const lines = [
      line("Novos", rep.added),
      line("Chave atualizada", rep.key_changed),
      line("Removidos (saíram da conta)", rep.removed),
      line("Sem mudança", rep.unchanged),
      line("Mantidos (fora da conta)", rep.kept),
    ].filter(Boolean);
    if (!lines.length) {
      const p = document.createElement("p");
      p.textContent = "A conta não tem aparelhos Wi-Fi com chave local.";
      lines.push(p);
    }
    result.replaceChildren(...lines);
    result.hidden = false;
    // A lista nova já foi aplicada; não precisa reiniciar.
    restart.hidden = true;
  }

  // ---- Login por QR ----
  const codeForm = $("qr-code-form");
  const scan = $("qr-scan");
  const account = $("qr-account");
  const status = $("qr-status");
  let polling = null;

  function stopPolling() {
    if (polling) clearTimeout(polling);
    polling = null;
  }

  function showStep(step) {
    codeForm.hidden = step !== "code";
    scan.hidden = step !== "scan";
    account.hidden = step !== "account";
  }

  function showAccount(acc) {
    $("acc-name").textContent = acc.username || `código ${acc.user_code}`;
    $("acc-sync").textContent = acc.last_sync
      ? `Última sincronização: ${acc.last_sync}.`
      : "Ainda não sincronizado.";
    showStep("account");
  }

  async function loadQr() {
    stopPolling();
    try {
      const acc = await invoke("account_status");
      if (acc.logged_in) return showAccount(acc);
    } catch (e) {
      errorEl.textContent = String(e);
    }
    codeForm.user_code.value = localStorage.getItem("iotctr.userCode") || "";
    showStep("code");
  }

  async function syncNow() {
    const btn = $("acc-sync-now");
    errorEl.textContent = "";
    btn.disabled = true;
    btn.textContent = "Sincronizando...";
    try {
      showReport(await invoke("account_sync"));
      showAccount(await invoke("account_status"));
    } catch (e) {
      errorEl.textContent = String(e);
    } finally {
      btn.disabled = false;
      btn.textContent = "Sincronizar agora";
    }
  }

  codeForm.addEventListener("submit", async (ev) => {
    ev.preventDefault();
    errorEl.textContent = "";
    result.hidden = true;
    const btn = $("qr-generate");
    const userCode = codeForm.user_code.value.trim();
    btn.disabled = true;
    btn.textContent = "Gerando...";
    try {
      const svg = await invoke("qr_start", { userCode });
      localStorage.setItem("iotctr.userCode", userCode);
      $("qr-image").innerHTML = svg;
      status.textContent = "Aguardando a confirmação no celular...";
      showStep("scan");
      const started = Date.now();
      const tick = async () => {
        if (!dialog.open || scan.hidden) return stopPolling();
        if (Date.now() - started > 5 * 60 * 1000) {
          status.textContent = "O QR code expirou. Volte e gere outro.";
          return stopPolling();
        }
        try {
          const acc = await invoke("qr_poll");
          if (acc) {
            stopPolling();
            showAccount(acc);
            await syncNow();
            if (gated()) {
              status.textContent = "";
              $("acc-sync").textContent = "Pronto! Abrindo o app...";
              setTimeout(() => invoke("restart_app"), 1200);
            }
            return;
          }
        } catch (e) {
          errorEl.textContent = String(e);
          return stopPolling();
        }
        polling = setTimeout(tick, 2000);
      };
      polling = setTimeout(tick, 2000);
    } catch (e) {
      errorEl.textContent = String(e);
    } finally {
      btn.disabled = false;
      btn.textContent = "Gerar QR code";
    }
  });

  $("qr-back").addEventListener("click", () => {
    stopPolling();
    errorEl.textContent = "";
    showStep("code");
  });
  $("acc-sync-now").addEventListener("click", syncNow);
  $("acc-logout").addEventListener("click", async () => {
    errorEl.textContent = "";
    try {
      await invoke("account_logout");
      // Volta para a tela de login.
      await invoke("restart_app");
    } catch (e) {
      errorEl.textContent = String(e);
    }
  });

  // ---- Conta de desenvolvedor ----
  const form = $("import-form");
  const go = $("import-go");

  async function loadDev() {
    form.secret.value = "";
    const info = await invoke("get_cloud_info");
    form.region.replaceChildren(...info.regions.map((r) => new Option(r.label, r.value)));
    form.region.value = info.settings.region || "us";
    form.client_id.value = info.settings.client_id || "";
    $("secret-saved").hidden = !info.settings.has_secret;
    form.secret.placeholder = info.settings.has_secret ? "(salvo neste PC)" : "";
    (form.client_id.value ? form.secret : form.client_id).focus();
  }

  $("forget-secret").addEventListener("click", async () => {
    await invoke("cloud_forget_secret");
    await loadDev();
  });

  form.addEventListener("submit", async (ev) => {
    ev.preventDefault();
    errorEl.textContent = "";
    go.disabled = true;
    go.textContent = "Buscando...";
    try {
      const rep = await invoke("cloud_import", {
        region: form.region.value,
        clientId: form.client_id.value.trim(),
        secret: form.secret.value.trim(),
        remember: form.remember.checked,
      });
      showReport(rep);
      await loadDev();
      if (gated()) setTimeout(() => invoke("restart_app"), 1500);
    } catch (e) {
      errorEl.textContent = String(e);
    } finally {
      go.disabled = false;
      go.textContent = "Buscar aparelhos";
    }
  });

  // ---- Tela de login: sem conta, o app não abre ----
  const gated = () => document.body.classList.contains("gate");

  async function gate() {
    let acc, info;
    try {
      [acc, info] = await Promise.all([invoke("account_status"), invoke("get_cloud_info")]);
    } catch (e) {
      return; // sem como saber: deixa o app abrir normalmente
    }
    // Entra direto quem já tem login por QR ou já usou a conta de desenvolvedor.
    if (acc.logged_in || info.settings.client_id) return;
    document.body.classList.add("gate");
    $("importer-title").textContent = "Entrar";
    errorEl.textContent = "";
    result.hidden = true;
    restart.hidden = true;
    setMode("qr");
    dialog.show();
    await loadQr();
  }

  // ---- Abrir/fechar ----
  async function open() {
    errorEl.textContent = "";
    result.hidden = true;
    restart.hidden = true;
    setMode("qr");
    dialog.showModal();
    await loadQr();
  }

  $("open-import").addEventListener("click", open);
  $("import-from-error").addEventListener("click", open);
  $("import-cancel").addEventListener("click", () => dialog.close());
  dialog.addEventListener("close", stopPolling);
  dialog.addEventListener("cancel", (ev) => gated() && ev.preventDefault());
  restart.addEventListener("click", () => invoke("restart_app"));

  // ---- Aviso quando a sincronização automática muda a lista ----
  const banner = $("sync-banner");
  listen("account-sync", (e) => {
    const rep = e.payload;
    const parts = [];
    if (rep.added.length) parts.push(`novos: ${rep.added.join(", ")}`);
    if (rep.removed.length) parts.push(`removidos: ${rep.removed.join(", ")}`);
    if (rep.key_changed.length) parts.push(`chave nova: ${rep.key_changed.join(", ")}`);
    $("sync-text").textContent = `A lista de aparelhos foi atualizada pela conta (${parts.join("; ")}).`;
    banner.hidden = false;
  });
  $("sync-later").addEventListener("click", () => (banner.hidden = true));

  gate();
})();
