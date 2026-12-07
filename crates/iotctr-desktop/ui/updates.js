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
    } catch (_) {}
  }

  $("auto-update").addEventListener("change", (ev) =>
    invoke("set_auto_update", { on: ev.target.checked }).catch((e) => toast(String(e)))
  );
  $("check-update").addEventListener("click", async () => {
    const btn = $("check-update");
    btn.disabled = true;
    try {
      const info = await invoke("update_check");
      if (info) {
        $("importer").close();
        offer(info);
      } else {
        toast("Você já está na versão mais nova.");
      }
    } catch (e) {
      toast(String(e));
    } finally {
      btn.disabled = false;
    }
  });
  $("update-now").addEventListener("click", install);
  $("update-later").addEventListener("click", () => (banner.hidden = true));
  listen("update-available", (e) => offer(e.payload));
  loadAbout();
})();
