// Roda dentro da página do YouTube Music: lê o que ela sabe e aperta os botões dela.
// Não usa cronômetros: com a página escondida, o navegador quase os para.
(() => {
  if (window.SM || location.host !== 'music.youtube.com') return;
  const post = m => window.chrome.webview.postMessage(m);
  const $ = s => document.querySelector(s);
  const app = () => $('ytmusic-app'), api = () => $('#movie_player'), bar = () => $('ytmusic-player-bar');
  const text = x => !x ? '' : x.simpleText || (x.runs || []).map(r => r.text).join('');
  const first = (o, k, deep = 9) => {
    if (!o || typeof o !== 'object' || deep < 0) return;
    if (o[k] !== undefined) return o[k];
    for (const i in o) { const r = first(o[i], k, deep - 1); if (r !== undefined) return r; }
  };
  const pic = o => { const t = first(o, 'thumbnails'); return t && t.length ? t[t.length - 1].url.replace(/^\/\//, 'https://') : ''; };
  const pick = (o, keys) => { const r = {}; for (const k of keys) if (o[k] !== undefined) r[k] = o[k]; return r; };
  // Só o necessário para tocar, em texto, para o programa guardar e devolver.
  const watch = e => {
    if (!e) return '';
    if (e.watchEndpoint) return JSON.stringify({ watchEndpoint: pick(e.watchEndpoint, ['videoId', 'playlistId', 'index', 'params', 'playerParams', 'playlistSetVideoId']) });
    if (e.watchPlaylistEndpoint) return JSON.stringify({ watchPlaylistEndpoint: pick(e.watchPlaylistEndpoint, ['playlistId', 'params']) });
    return '';
  };
  const kind = b => first(b, 'pageType') || '';
  const browse = e => { const b = e && e.browseEndpoint; return b ? { b: b.browseId, bp: b.params || '', bk: kind(b) } : {}; };
  const links = runs => {
    const o = {};
    for (const r of runs || []) {
      const b = r.navigationEndpoint && r.navigationEndpoint.browseEndpoint;
      if (!b) continue;
      const k = kind(b);
      if (/ARTIST|USER_CHANNEL/.test(k) && !o.ar) o.ar = b.browseId;
      if (/ALBUM/.test(k) && !o.al) o.al = b.browseId;
    }
    return o;
  };
  const liked = o => first(o, 'likeStatus') === 'LIKE' ? 1 : 0;
  const row = r => {
    const cols = (r.flexColumns || []).map(c => c.musicResponsiveListItemFlexColumnRenderer.text || {});
    const runs = cols.flatMap(c => c.runs || []);
    const play = first(r.overlay, 'playNavigationEndpoint') || (cols[0] && cols[0].runs && cols[0].runs[0] && cols[0].runs[0].navigationEndpoint);
    const v = (r.playlistItemData && r.playlistItemData.videoId) || (play && play.watchEndpoint && play.watchEndpoint.videoId) || '';
    return {
      t: text(cols[0]), s: text(cols[1]), s2: text(cols[2]), i: pic(r.thumbnail), v, e: watch(play),
      d: text(first(r.fixedColumns, 'text')), n: text(r.index), x: /GREY/.test(r.musicItemRendererDisplayPolicy || '') ? 1 : 0,
      l: liked(r.menu), ...browse(r.navigationEndpoint), ...links(runs)
    };
  };
  const card = r => {
    const play = first(r.thumbnailOverlay, 'playNavigationEndpoint') || r.navigationEndpoint;
    return {
      t: text(r.title), s: text(r.subtitle), i: pic(r.thumbnailRenderer), e: watch(play), c: 1,
      v: (play && play.watchEndpoint && play.watchEndpoint.videoId) || '', ...browse(r.navigationEndpoint), ...links(r.subtitle && r.subtitle.runs)
    };
  };
  const top = r => {
    const tap = (r.title.runs || [{}])[0].navigationEndpoint || r.onTap || {};
    const play = first(r.thumbnailOverlay, 'playNavigationEndpoint') || first(r.buttons, 'watchEndpoint') && { watchEndpoint: first(r.buttons, 'watchEndpoint') } || tap;
    return { t: text(r.title), s: text(r.subtitle), i: pic(r.thumbnail), e: watch(play), v: (play.watchEndpoint && play.watchEndpoint.videoId) || '', ...browse(tap), ...links(r.subtitle && r.subtitle.runs) };
  };
  // Percorre a resposta na ordem da página e junta em partes: título e itens.
  const parts = root => {
    const out = [], chips = []; let more = '', head = null;
    const add = (t, it, b) => {
      const last = out[out.length - 1];
      if (!t && last && !last.t && last.it.length && !!last.it[0].c === !!it.c) last.it.push(it);
      else out.push({ t: t || '', it: [it], ...(b || {}) });
    };
    const shelf = (t, list, b) => {
      const n = { t: t || '', it: [], ...(b || {}) };
      for (const c of list || []) {
        if (c.musicResponsiveListItemRenderer) n.it.push(row(c.musicResponsiveListItemRenderer));
        else if (c.musicTwoRowItemRenderer) n.it.push(card(c.musicTwoRowItemRenderer));
        else if (c.continuationItemRenderer) more = first(c, 'token') || more;
      }
      n.it = n.it.filter(i => i.t && (i.e || i.b));
      if (n.it.length) out.push(n);
    };
    const walk = o => {
      if (!o || typeof o !== 'object') return;
      if (Array.isArray(o)) return o.forEach(walk);
      for (const k in o) {
        const r = o[k];
        if (k === 'header' && r) {
          const h = r.musicImmersiveHeaderRenderer || r.musicVisualHeaderRenderer || r.musicHeaderRenderer;
          if (h && h.title) head = { t: text(h.title), s: text(h.subscriptionButton && first(h, 'subscriberCountText')), i: pic(h.thumbnail || h.foregroundThumbnail), e: watch(first(h.playButton, 'navigationEndpoint')), ra: watch(first(h.startRadioButton, 'navigationEndpoint')), ar: 1 };
          walk(r);
        } else if (k === 'musicResponsiveHeaderRenderer') {
          const s = [text(r.straplineTextOne), text(r.subtitle), text(r.secondSubtitle)].filter(Boolean);
          head = { t: text(r.title), s: s.join('\n'), i: pic(r.thumbnail), e: watch(first(r.buttons, 'playNavigationEndpoint')), ...links(r.straplineTextOne && r.straplineTextOne.runs) };
        } else if (k === 'musicCarouselShelfRenderer') {
          const h = r.header && r.header.musicCarouselShelfBasicHeaderRenderer || {};
          shelf(text(h.title), r.contents, browse(first(h.moreContentButton, 'navigationEndpoint')));
        } else if (k === 'musicShelfRenderer' || k === 'musicPlaylistShelfRenderer') {
          const c = first(r.continuations, 'continuation'); if (c) more = c;
          shelf(text(r.title), r.contents, browse(r.bottomEndpoint || (r.title && r.title.runs && r.title.runs[0].navigationEndpoint)));
        } else if (k === 'gridRenderer') {
          const c = first(r.continuations, 'continuation'); if (c) more = c;
          shelf(text(first(r.header, 'title')), r.items);
        } else if (k === 'continuationItems') shelf('', r);
        else if (k === 'musicCardShelfRenderer') { add('top', top(r)); out.push({ t: '', it: (r.contents || []).filter(c => c.musicResponsiveListItemRenderer).map(c => row(c.musicResponsiveListItemRenderer)) }); }
        else if (k === 'musicResponsiveListItemRenderer') { const i = row(r); if (i.t && (i.e || i.b)) add('', i); }
        else if (k === 'chipCloudChipRenderer') {
          const e = r.navigationEndpoint || {}, q = e.searchEndpoint || e.browseEndpoint;
          if (q && text(r.text)) chips.push({ t: text(r.text), p: q.params || '', b: q.browseId || '', on: r.isSelected ? 1 : 0 });
        } else if (k === 'continuations' && Array.isArray(r)) { const c = first(r, 'continuation'); if (c) more = c; }
        else if (!/menu|overlay|thumbnail|tracking|logging|microformat|musicDescriptionShelf/i.test(k)) walk(r);
      }
    };
    walk(root.contents || root.continuationContents || root.onResponseReceivedActions || root);
    walk({ header: root.header });
    return { head, parts: out.filter(p => p.it.length), chips, more };
  };
  const call = (id, path, body, done) => app().networkManager.fetch(path, body)
    .then(r => { if (r && r.error) throw new Error(r.error.message); return done(r); })
    .then(m => post({ k: 'page', id, ...m }))
    .catch(e => post({ k: 'fail', id, why: String(e && e.message || e).slice(0, 200) }));
  // ---- fila e estado ----
  const inner = i => { const w = i.playlistPanelVideoWrapperRenderer; return w ? w.primaryRenderer.playlistPanelVideoRenderer : i.playlistPanelVideoRenderer; };
  const store = () => { const q = app() && app().queue; return q && q.store && typeof q.store.getState === 'function' ? q.store : q && q.store && q.store.store; };
  // Os artistas, um a um: os pedaços entre eles são só "," e "e".
  const names = r => ((r.shortBylineText || {}).runs || []).map(x => x.text.trim()).filter(x => x && !/^([,&•]|e|and|y|x|feat\.?)$/i.test(x)).join('\n');
  const sort = r => r && first(r.navigationEndpoint, 'musicVideoType') || '';
  const isClip = s => !!s && !/_ATV$/.test(s);
  // 2: há a música e o clipe. 1: só o vídeo. 0: só a música.
  const films = i => {
    const w = i.playlistPanelVideoWrapperRenderer, r = inner(i);
    if (w && (w.counterpart || []).length) return 2;
    return isClip(sort(r)) ? 1 : 0;
  };
  const track = (r, i) => ({ by: names(r), f: films(i), t: text(r.title), s: text(r.shortBylineText), i: pic(r.thumbnail), v: r.videoId || '', d: text(r.lengthText), l: liked(r.menu), ...links(r.longBylineText && r.longBylineText.runs) });
  // A música e o clipe dela são dois vídeos na mesma linha da fila.
  const ids = i => {
    const w = i.playlistPanelVideoWrapperRenderer, all = w ? [w.primaryRenderer, ...(w.counterpart || []).map(c => c.counterpartRenderer)] : [i];
    return all.map(r => r && r.playlistPanelVideoRenderer && r.playlistPanelVideoRenderer.videoId).filter(Boolean);
  };
  let was = {}, tapped = false, fix = null, begun = '', settled = '', loud = null, full = 1, soft = -1;
  const raw = i => { const s = store(), q = s && s.getState().queue; return q && (i < q.items.length ? q.items[i] : (q.automixItems || [])[i - q.items.length]); };
  const list = q => q.items.concat(q.automixItems || []);
  const queue = () => {
    const s = store(); if (!s) return;
    const q = s.getState().queue;
    if (q.items !== was.items || q.automixItems !== was.auto) {
      was.items = q.items; was.auto = q.automixItems;
      post({ k: 'queue', it: list(q).map(i => { const r = inner(i); return r ? track(r, i) : { t: '' }; }) });
    }
    // Às vezes a página marca a primeira da fila e toca outra: vale a que toca.
    const v = current(), sel = q.selectedItemIndex;
    if (v && v === begun) {
      const has = i => ids(q.items[i] || {}).includes(v);
      fix = null;
      if (sel != null && !has(sel)) { const j = q.items.findIndex((_, i) => has(i)); if (j >= 0) fix = { sel, at: j }; }
    }
    const at = fix && fix.sel === sel ? fix.at : sel, now = `${at} ${q.repeatMode} ${q.shuffleEnabled}`;
    was.at = at;
    aim();
    if (now !== was.now) { was.now = now; post({ k: 'at', at: at == null ? -1 : at, rep: q.repeatMode === 'ALL' ? 1 : q.repeatMode === 'ONE' ? 2 : 0, mix: q.shuffleEnabled ? 1 : 0 }); }
    like();
  };
  const like = () => {
    const s = store(); if (!s) return;
    const st = s.getState(), L = (st.likeStatus || {}).videos || {}, e = $('ytmusic-player-bar ytmusic-like-button-renderer'), b = e && e.data;
    // Trocando de música, o botão ainda é o da anterior: só vale se for desta linha da fila.
    const all = ids(st.queue.items[was.at] || {}), v = all[0], t = b && b.target && b.target.videoId;
    if (!v || !all.includes(current())) return;
    was.knew = '';
    const k = all.find(i => L[i]), on = k ? L[k] === 'LIKE' : b && b.likeStatus === 'LIKE';
    if (!k && !all.includes(t)) return;
    was.knew = current();
    const now = v + (on ? 1 : 0);
    if (now !== was.like) { was.like = now; post({ k: 'like', v, on: on ? 1 : 0 }); }
  };
  // Música ou clipe: aperta o botão da página, que sabe trocar de um para o outro no mesmo ponto.
  // Vale o que toca de verdade: apertado antes de a fila chegar, o botão muda e o clipe continua.
  let film = null, tried = '', look = '';
  const aim = () => {
    const v = current(); if (film === null || !v || v !== begun) return;
    if (isFilm() === film) { tried = ''; return; }
    const all = ids(raw(was.at) || {}), key = v + film + all.length;
    if (tried === key || !all.includes(v)) return;
    const av = $('ytmusic-av-toggle'), press = b => { const e = av.querySelector(b ? '.video-button' : '.song-button'); if (e) e.click(); };
    if (!av) return;
    tried = key;
    // O botão já está no lado certo, mas toca o outro: vai e volta.
    if (all.length > 1 && (av.playbackMode === 'OMV_PREFERRED') === film) press(!film);
    press(film);
  };
  const quality = () => {
    const a = api(); if (!a || !a.setPlaybackQualityRange) return;
    const now = a.getPlaybackQuality ? a.getPlaybackQuality() : '';
    if (look ? now !== look : !/^(tiny|small)$/.test(now)) a.setPlaybackQualityRange(look || 'small', look || 'small');
  };
  // Mudar a qualidade recarrega a música do começo: tem de ser antes do primeiro som, ou ele se ouve duas vezes.
  let graded = '';
  document.addEventListener('loadstart', x => {
    const v = current(), now = v + ' ' + look;
    if (x.target.tagName !== 'VIDEO' || !v || now === graded) return;
    graded = now; quality();
  }, true);
  const isFilm = () => { const a = api(), r = a && a.getPlayerResponse && a.getPlayerResponse(); return isClip(r && r.videoDetails && r.videoDetails.musicVideoType); };
  // Só o vídeo à vista, do tamanho da página: os botões são os do programa.
  const dress = on => {
    let s = document.getElementById('sm-film');
    if (!s) {
      s = document.createElement('style'); s.id = 'sm-film';
      s.textContent = `html.sm-film, html.sm-film body { background: #000 !important; overflow: hidden !important; }
html.sm-film body, html.sm-film body * { visibility: hidden !important; transition: none !important; animation: none !important; }
html.sm-film .sm-up { transform: none !important; translate: none !important; scale: none !important; backdrop-filter: none !important; container-type: normal !important; contain: none !important; overflow: visible !important; opacity: 1 !important; filter: none !important; perspective: none !important; will-change: auto !important; clip-path: none !important; display: block !important; }
html.sm-film #movie_player { position: fixed !important; inset: 0 !important; width: 100vw !important; height: 100vh !important; z-index: 2147483647 !important; background: #000 !important; }
html.sm-film #movie_player, html.sm-film #movie_player .html5-video-container, html.sm-film #movie_player video { visibility: visible !important; opacity: 1 !important; }
html.sm-film #movie_player .html5-video-container { position: absolute !important; inset: 0 !important; width: 100% !important; height: 100% !important; }
html.sm-film #movie_player video { position: absolute !important; left: 0 !important; top: 0 !important; width: 100% !important; height: 100% !important; object-fit: contain !important; transform: none !important; display: block !important; }`;
      document.documentElement.appendChild(s);
    }
    document.querySelectorAll('.sm-up').forEach(e => e.classList.remove('sm-up'));
    if (on) for (let e = $('#movie_player'); e && (e = e.parentElement) && e !== document.body;) e.classList.add('sm-up');
    document.documentElement.classList.toggle('sm-film', on);
  };
  const current = () => { const d = api() && api().getVideoData && api().getVideoData(); return d && d.video_id || ''; };
  const state = () => {
    const v = $('video'); if (!v) return;
    const d = isFinite(v.duration) ? v.duration : 0;
    post({ k: 'st', on: !v.paused && !v.ended ? 1 : 0, wait: v.readyState < 3 && !v.paused ? 1 : 0, c: v.currentTime, d, v: current(), f: isFilm() ? 1 : 0, ad: $('.ad-showing') ? 1 : 0 });
  };
  for (const e of ['play', 'pause', 'playing', 'waiting', 'seeked', 'durationchange', 'ended', 'emptied'])
    document.addEventListener(e, x => { if (x.target.tagName === 'VIDEO') { state(); hook(); queue(); } }, true);
  // O que a pessoa pediu. Logo depois de trocar de música a página às vezes ignora o tocar ou o pausar.
  let want = null;
  for (const e of ['durationchange', 'canplay', 'playing'])
    document.addEventListener(e, x => {
      const v = x.target, a = api(); if (v.tagName !== 'VIDEO' || !a || !a.playVideo || !isFinite(v.duration)) return;
      if (want === true && v.paused && !v.ended) a.playVideo();
      if (want === false && !v.paused) a.pauseVideo();
    }, true);
  document.addEventListener('ended', () => { if (want === false) want = null; }, true);
  // O player só aceita inteiros e não desce de 5 em 100. O que falta para o pedido se acerta no próprio vídeo.
  const soften = () => {
    const a = api(), v = $('video'); if (!loud || !a || !a.getVolume || !v) return;
    if (v.volume !== soft) full = v.volume; // quem escreveu este foi o player
    const at = Math.min(1, full * loud / (a.getVolume() || loud));
    if (v.volume !== at) v.volume = at;
    soft = at === full ? -1 : v.volume;
  };
  const volume = () => { const a = api(); if (loud && a && a.setVolume) { a.setVolume(loud); a.unMute(); soften(); } };
  document.addEventListener('volumechange', x => { if (x.target.tagName === 'VIDEO') soften(); }, true);
  document.addEventListener('loadedmetadata', x => { if (x.target.tagName === 'VIDEO') volume(); }, true);
  document.addEventListener('timeupdate', x => {
    const v = x.target; if (v.tagName !== 'VIDEO' || !v.currentTime) return;
    soften();
    const n = current(), a = api();
    if (n !== begun) {
      begun = n; volume(); state(); queue(); aim();
      if (look) dress(true);
    }
    if (was.knew !== n) like();
    // Mudar a qualidade recarrega o vídeo; a página só pode se esconder depois disso.
    if (n !== settled && v.currentTime > 2) { settled = n; post({ k: 'run' }); state(); like(); }
  }, true);
  const hook = () => { const s = store(); if (s && !tapped) { tapped = true; s.subscribe(queue); queue(); } };
  // A pessoa mexeu no programa, então está aí: a página conta como se fosse nela.
  const here = () => { window._lact = Date.now(); };
  window.SM = {
    ready: () => !!(app() && app().networkManager && window.ytcfg) && (hook(), { in: ytcfg.get('LOGGED_IN') ? 1 : 0 }),
    browse: (id, b, p) => call(id, '/browse', p ? { browseId: b, params: p } : { browseId: b }, parts),
    more: (id, c) => call(id, '/browse', { continuation: c }, parts),
    search: (id, q, p) => call(id, '/search', p ? { query: q, params: p } : { query: q }, parts),
    hint: (id, q) => call(id, '/music/get_search_suggestions', { input: q }, r => ({ parts: [], chips: [], hint: (r.contents || []).flatMap(c => first(c, 'contents') || []).filter(c => c.searchSuggestionRenderer).map(c => text(c.searchSuggestionRenderer.suggestion)) })),
    go: e => { here(); want = true; app().dispatchEvent(new CustomEvent('yt-navigate', { bubbles: true, composed: true, detail: { endpoint: e } })); },
    play: on => { here(); want = on; const a = api(); if (a && a.playVideo) on ? a.playVideo() : a.pauseVideo(); },
    seek: t => { here(); const a = api(); if (a && a.seekTo) a.seekTo(t, true); },
    volume: v => { loud = v; volume(); },
    film: on => { here(); film = on; tried = ''; aim(); },
    // Com o vídeo à vista vem a imagem boa; sem ele, a menor que houver.
    look: q => { look = q; dress(!!q); quality(); },
    words: v => app().networkManager.fetch('/next', { videoId: v, isAudioOnly: true })
      .then(r => (first(r, 'tabs', 14) || []).map(t => first(t, 'browseId')).find(b => /^MPLY/.test(b || '')))
      .then(b => b ? app().networkManager.fetch('/browse', { browseId: b }) : null)
      .then(r => { const d = r && first(r, 'musicDescriptionShelfRenderer', 14); post({ k: 'words', v, w: d ? text(d.description) : '', src: d ? text(d.footer) : '' }); })
      .catch(() => post({ k: 'words', v, w: '', src: '' })),
    next: () => { here(); want = true; bar().querySelector('.next-button').click(); },
    back: () => { here(); want = true; bar().querySelector('.previous-button').click(); },
    repeat: () => { here(); bar().onRepeatButtonClick(); },
    mix: () => { here(); bar().onShuffleButtonClick(); },
    pick: i => {
      here(); want = true;
      const it = raw(i); if (!it) return;
      try { app().queue.selectQueueItem(it); } catch (e) { SM.go({ watchEndpoint: { videoId: inner(it).videoId } }); }
    },
    drop: i => { here(); const it = raw(i); if (it) app().queue.removeItem(it); },
    add: (v, soon) => {
      here();
      const s = store(), q = s.getState().queue;
      return app().networkManager.fetch('/music/get_queue', { queueContextParams: q.queueContextParams, queueInsertPosition: soon ? 'INSERT_AFTER_CURRENT_VIDEO' : 'INSERT_AT_END', videoIds: [v] })
        .then(r => {
          const items = (r.queueDatas || []).map(d => d.content).filter(Boolean);
          if (!items.length) throw new Error('vazio');
          app().queue.store.dispatch({ type: 'ADD_ITEMS', payload: { nextQueueItemId: q.nextQueueItemId, index: soon ? (q.selectedItemIndex || 0) + 1 : q.items.length, items, shuffleEnabled: false, shouldAssignIds: true } });
          post({ k: 'added', soon: soon ? 1 : 0 });
        }).catch(e => post({ k: 'fail', id: 0, why: String(e && e.message || e) }));
    },
    like: (v, on) => {
      here();
      return app().networkManager.fetch(on ? '/like/like' : '/like/removelike', { target: { videoId: v } })
        .then(r => { if (r && r.error) throw new Error(r.error.message); app().queue.store.dispatch({ type: 'SET_LIKE_STATUS', payload: { videoId: v, likeStatus: on ? 'LIKE' : 'INDIFFERENT' } }); was.like = v + (on ? 1 : 0); post({ k: 'like', v, on: on ? 1 : 0 }); })
        .catch(e => post({ k: 'fail', id: 0, why: String(e && e.message || e) }));
    }
  };
})();
