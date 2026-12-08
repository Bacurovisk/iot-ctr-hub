// Atualizações: aviso de versão nova (vinda do GitHub Releases) e opção de procurar ao abrir.
(() => {
  const { invoke } = window.__TAURI__.core;
  const { listen } = window.__TAURI__.event;
  const $ = (id) => document.getElementById(id);
  const banner = $("update-banner");
  const toast = (m) => window.hub.toast(m);

  function offer(info) {
    $("update-text").textContent = `Nova versão disponível: ${info.version}.`;
    banner.hidden = false;
  }

  async function install() {
    const btn = $("update-now");
    btn.disabled = true;
    btn.textContent = "Baixando...";
    try {
      // Baixa, confere a assinatura e roda o instalador; o app fecha e abre de novo.
      await invoke("update_install");
    } catch (e) {
      toast(String(e));
      btn.disabled = false;
      btn.textContent = "Atualizar agora";
    }
  }

  async function loadAbout() {
    try {
      const a = await invoke("get_about");
      $("about-version").textContent = `Versão ${a.version}`;
      $("auto-update").checked = a.auto_update;
      $("autostart").checked = a.autostart;
    } catch (_) {}
  }

  $("auto-update").addEventListener("change", (ev) =>
    invoke("set_auto_update", { on: ev.target.checked }).catch((e) => toast(String(e)))
  );
  $("autostart").addEventListener("change", (ev) =>
    invoke("set_autostart", { on: ev.target.checked }).catch((e) => {
      ev.target.checked = !ev.target.checked;
      $("update-status").textContent = String(e);
    })
  );
  // O resultado aparece ao lado do botão: o aviso flutuante fica atrás da janela Conta.
  $("check-update").addEventListener("click", async () => {
    const btn = $("check-update");
    const status = $("update-status");
    btn.disabled = true;
    status.textContent = "Procurando...";
    try {
      const info = await invoke("update_check");
      if (info) {
        status.textContent = "";
        $("importer").close();
        offer(info);
      } else {
        status.textContent = "Você já está na versão mais nova.";
      }
    } catch (e) {
      status.textContent = String(e);
    } finally {
      btn.disabled = false;
    }
  });
  $("update-now").addEventListener("click", install);
  $("update-later").addEventListener("click", () => (banner.hidden = true));
  listen("update-available", (e) => offer(e.payload));
  loadAbout();
})();
