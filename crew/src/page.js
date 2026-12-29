// Roda num canto separado da página: ela não vê nem muda o que está aqui.
globalThis.crew ??= (() => {
  let els = [];
  const ROLES = ["button", "link", "checkbox", "radio", "switch", "tab", "menuitem", "menuitemcheckbox", "menuitemradio", "option", "combobox", "textbox", "searchbox", "slider", "treeitem"];
  const KIND = { A: "link", BUTTON: "botão", SELECT: "lista", TEXTAREA: "campo", SUMMARY: "botão" };
  const SKIP = ["SCRIPT", "STYLE", "NOSCRIPT", "TEMPLATE", "SVG", "HEAD", "CANVAS", "OBJECT"];
  const clean = (s, n) => { s = (s || "").replace(/\s+/g, " ").trim(); return s.length > n ? s.slice(0, n) + "…" : s; };
  const role = e => (e.getAttribute("role") || "").toLowerCase();
  // Muitos sites fazem botões de um texto comum: o que os entrega é a mãozinha do ponteiro. Vale
  // o elemento de fora, e um cartão inteiro, cheio de texto, não é um botão.
  const hand = e => {
    if (e.nodeType !== 1 || ["LABEL", "BODY", "HTML", "IFRAME"].includes(e.tagName)) return false;
    const w = e.ownerDocument.defaultView, on = x => x && w.getComputedStyle(x).cursor === "pointer";
    if (!on(e) || on(e.parentElement || e.getRootNode().host)) return false;
    const r = e.getBoundingClientRect();
    return r.width > 1 && r.height > 1 && (e.textContent || "").trim().length <= 120;
  };
  // O rótulo é o que se clica quando a caixa dele fica escondida.
  const stand = e => e.tagName === "LABEL" && e.control && ["checkbox", "radio"].includes(e.control.type) && !shown(e.control);
  const acts = e => stand(e) || real(e) || hand(e);
  const real = e => e.tagName === "A" && e.hasAttribute("href") || e.tagName === "INPUT" && e.type !== "hidden" || ["BUTTON", "SELECT", "TEXTAREA", "SUMMARY"].includes(e.tagName) || ROLES.includes(role(e)) || e.hasAttribute("onclick") || e.isContentEditable && !e.parentElement?.isContentEditable;
  const field = e => e.tagName === "INPUT" && !["button", "submit", "reset", "image", "checkbox", "radio", "file"].includes(e.type) || e.tagName === "TEXTAREA" || e.isContentEditable;
  const shown = e => { const c = e.ownerDocument.defaultView.getComputedStyle(e); return c.display !== "none" && c.visibility !== "hidden"; };
  // O texto de um rótulo, sem o do campo que está dentro dele.
  const tag = l => { if (!l) return ""; const c = l.cloneNode(true); c.querySelectorAll("select,textarea,script,style").forEach(x => x.remove()); return c.textContent; };
  const name = e => {
    const by = (e.getAttribute("aria-labelledby") || "").split(/\s+/).map(i => i && e.getRootNode().getElementById?.(i)?.textContent || "").join(" ");
    const own = field(e) || e.tagName === "SELECT" ? "" : e.innerText || e.textContent;
    const press = ["submit", "button", "reset"].includes(e.type) && e.tagName === "INPUT" ? e.value : "";
    return clean(e.getAttribute("aria-label") || by || tag(e.labels?.[0]) || own || press || e.placeholder || e.title || e.querySelector?.("img[alt]")?.alt || e.getAttribute("alt") || e.name || e.dataset?.tooltip || e.dataset?.title || (field(e) ? "" : bare(e)), 120);
  };
  // Um ícone sem nome ainda diz algo pelas classes dele.
  const bare = e => { const c = [e, ...e.querySelectorAll("*")].map(x => x.getAttribute("class") || "").find(c => c.trim()); return c ? "sem nome: " + clean(c, 60) : ""; };
  const line = e => {
    const kind = stand(e) ? (e.control.type === "radio" ? "opção" : "caixa") : field(e) ? "campo" : e.type === "checkbox" ? "caixa" : e.type === "radio" ? "opção" : e.type === "file" ? "arquivo" : KIND[e.tagName] || role(e) || "botão";
    let s = `[${els.push(e)}] ${kind} "${name(e)}"`;
    if (e.tagName === "A") { const h = e.href; if (/^https?:/.test(h)) s += " → " + clean(h.startsWith(location.origin) ? h.slice(location.origin.length) : h, 140); }
    if (field(e)) { const v = e.type === "password" ? (e.value ? "•••" : "") : e.isContentEditable ? e.innerText : e.value; if (v) s += ` = "${clean(v, 200)}"`; if (e.type === "password") s += " (senha)"; }
    if (e.tagName === "SELECT") s += ` = "${clean(e.selectedOptions[0]?.text, 80)}" de ${JSON.stringify([...e.options].slice(0, 30).map(o => clean(o.text, 60)))}`;
    if (e.checked || stand(e) && e.control.checked || e.getAttribute("aria-checked") === "true") s += " (marcada)";
    if (e.getAttribute("aria-expanded")) s += e.getAttribute("aria-expanded") === "true" ? " (aberta)" : " (fechada)";
    if (e.getAttribute("aria-selected") === "true") s += " (escolhida)";
    if (e.disabled || e.getAttribute("aria-disabled") === "true") s += " (desligado)";
    return s;
  };
  const read = () => {
    els = [];
    const out = [];
    let cur = "";
    const flush = () => { const s = cur.replace(/[ \t\n]+/g, " ").trim(); if (s) out.push(s); cur = ""; };
    const walk = (n, deep) => {
      if (deep > 250 || els.length > 3000) return;
      if (n.nodeType === 3) { const c = n.parentElement?.closest("label")?.control; if (!c || !real(c) || !shown(c)) cur += n.data; return; }
      if (n.nodeType !== 1 && n.nodeType !== 11 && n.nodeType !== 9) return;
      if (n.nodeType === 1) {
        // O campo de arquivo costuma ficar escondido atrás de um botão bonito.
        if (n.tagName === "INPUT" && n.type === "file" && !shown(n)) { flush(); out.push(line(n)); return; }
        if (SKIP.includes(n.tagName.toUpperCase()) && !(/^svg$/i.test(n.tagName) && hand(n)) || n.getAttribute("aria-hidden") === "true" && !acts(n) || !shown(n)) return;
        if (n.tagName === "IFRAME") {
          flush();
          let d = null; try { d = n.contentDocument; } catch {}
          const r = n.getBoundingClientRect();
          if (d?.body) walk(d.body, deep + 1); else if (r.width > 40 && r.height > 40) out.push(`(quadro de outro site, só dá para ver na foto: ${clean(n.src, 100)})`);
          flush(); return;
        }
        if (n.tagName === "BR") { flush(); return; }
        if (n.tagName === "IMG" && !hand(n)) { if (n.alt) cur += ` (imagem: ${clean(n.alt, 100)}) `; return; }
        if (acts(n)) {
          const inner = !field(n) && n.tagName !== "SELECT" && [...n.querySelectorAll("a[href],button,input,select,textarea,[role]")].some(c => acts(c) && shown(c));
          flush(); out.push(line(n));
          if (!inner) return;
        }
      }
      const c = n.nodeType === 1 ? n.ownerDocument.defaultView.getComputedStyle(n).display : "block";
      const block = !/^(inline|contents)/.test(c);
      if (block) flush();
      const h = n.nodeType === 1 && /^H([1-6])$/.exec(n.tagName);
      if (h) cur += "#".repeat(+h[1]) + " ";
      if (n.tagName === "TD" || n.tagName === "TH") cur += "| ";
      const kids = n.shadowRoot ? n.shadowRoot.childNodes : n.tagName === "SLOT" && n.assignedNodes().length ? n.assignedNodes() : n.childNodes;
      for (const k of kids) walk(k, deep + 1);
      if (block) flush();
    };
    if (document.body) walk(document.body, 0);
    flush();
    return out.join("\n");
  };
  const same = (a, b) => { const f = s => clean(s, 500).toLowerCase().replace(/[…"“”]/g, "").trim(); return f(a) === f(b); };
  // Acha o elemento e confere se é mesmo o que o agente disse que é.
  const find = (i, what) => {
    const e = els[i - 1];
    if (!e) return { bad: els.length ? `Não há o número ${i} na última leitura.` : "A página mudou. Leia de novo antes de agir." };
    if (!e.isConnected) return { bad: `O número ${i} saiu da página. Leia de novo.` };
    if (!same(what, name(e))) return { bad: `O número ${i} é "${name(e)}", e não "${clean(what, 80)}". Leia de novo e use o número certo.` };
    return { e };
  };
  const place = (i, what) => {
    const { e, bad } = find(i, what);
    if (bad) return { bad };
    if (e.disabled) return { bad: "Está desligado na página." };
    e.scrollIntoView({ block: "center", inline: "center", behavior: "instant" });
    const r = [...e.getClientRects()].find(r => r.width > 1 && r.height > 1);
    if (!r) return { hidden: true };
    let x = r.x + r.width / 2, y = r.y + r.height / 2;
    let t = e.getRootNode().elementFromPoint(x, y);
    const up = (a, b) => { for (; a; a = a.parentNode || a.host) if (a === b) return true; return false; };
    if (t && !up(t, e) && !up(e, t) && ![...(e.labels || [])].some(l => up(t, l))) return { bad: `Está coberto por <${t.tagName.toLowerCase()}> "${clean(t.innerText, 60)}". Feche isso antes.` };
    for (let w = e.ownerDocument.defaultView; w !== window && w.frameElement; w = w.parent) { const f = w.frameElement.getBoundingClientRect(); x += f.x + w.frameElement.clientLeft; y += f.y + w.frameElement.clientTop; }
    return { x, y };
  };
  const press = (i, what) => { const { e, bad } = find(i, what); if (bad) return { bad }; e.click(); return {}; };
  const tell = e => { e.dispatchEvent(new Event("input", { bubbles: true })); e.dispatchEvent(new Event("change", { bubbles: true })); };
  // Deixa o campo pronto para receber o texto; os de data e parecidos já recebem aqui.
  const ready = (i, what, text) => {
    const { e, bad } = find(i, what);
    if (bad) return { bad };
    if (!field(e)) return { bad: "Isso não é um campo de escrever." };
    if (e.disabled || e.readOnly) return { bad: "Esse campo não aceita texto." };
    e.scrollIntoView({ block: "center", behavior: "instant" });
    e.focus();
    if (["date", "time", "month", "week", "datetime-local", "color", "range"].includes(e.type)) {
      Object.getOwnPropertyDescriptor(e.ownerDocument.defaultView.HTMLInputElement.prototype, "value").set.call(e, text);
      tell(e);
      return e.value ? { done: true } : { bad: "O campo não aceitou esse valor. Datas são AAAA-MM-DD e horas são HH:MM." };
    }
    if (e.isContentEditable) e.ownerDocument.defaultView.getSelection().selectAllChildren(e); else e.select();
    return {};
  };
  const pick = (i, what, text) => {
    const { e, bad } = find(i, what);
    if (bad) return { bad };
    const o = e.tagName === "SELECT" && [...e.options].find(o => clean(o.text, 200).toLowerCase() === clean(text, 200).toLowerCase());
    if (!o) return { bad: e.tagName === "SELECT" ? "Essa opção não está na lista." : "Isso não é uma lista. Clique nela e escolha." };
    e.value = o.value;
    tell(e);
    return {};
  };
  // O campo de arquivo da página, se há um só.
  const only = many => {
    const all = [];
    const look = r => r.querySelectorAll("*").forEach(e => { if (e.tagName === "INPUT" && e.type === "file" && !e.disabled) all.push(e); if (e.shadowRoot) look(e.shadowRoot); });
    look(document);
    return all.length === 1 && (!many || all[0].multiple) ? all[0] : null;
  };
  return { read, place, press, ready, pick, only };
})();
