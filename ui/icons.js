const glyphs={
  gpu:'M2 4h2v16M4 6h18v11H4M8 17v2h8v-2M13 11.5a3 3 0 1 1-6 0 3 3 0 1 1 6 0M16 10h3m-3 3h3',
  export:'M12 16V3m-5 5 5-5 5 5M4 14v6h16v-6',
  create:'M3 5h18v14H3z M3 10h18M9 10v9',
  gallery:'M3 3h7v7H3zM14 3h7v7h-7zM3 14h7v7H3zM14 14h7v7h-7z',
  settings:'M10 2h4l.6 2.4 2.1 1.2 2.5-.6 2 3.6-1.7 1.8v3.1l1.7 1.9-2 3.6-2.5-.6-2.1 1.2L14 22h-4l-.6-2.4-2.1-1.2-2.5.6-2-3.6 1.7-1.9v-3.1L2.8 8.6l2-3.6 2.5.6 2.1-1.2Z M15.4 12a3.4 3.4 0 1 1-6.8 0 3.4 3.4 0 1 1 6.8 0',
  x:'M5 5l14 14M19 5 5 19',minus:'M4 12h16',square:'M5 5h14v14H5z',
  type:'M4 7V4h16v3M12 4v16m-4 0h8',
  frames:'M2 6h16v14H2z M6 3h15v13 M2 16l5-5 4 4 3-3 4 4 M13 9h.1',
  assets:'M12 2l10 5-10 5L2 7z M2 12l10 5 10-5 M2 17l10 5 10-5',
  trash:'M3 6h18M9 6V3h6v3M5.5 6l1 15h11l1-15M10 10v7m4-7v7',
  reset:'M4 10a8 8 0 1 1 1 7 M4 4v6h6',
  flip:'M3 8h17l-4-4 M21 16H4l4 4',
  dice:'M6 3h12q3 0 3 3v12q0 3-3 3H6q-3 0-3-3V6q0-3 3-3z M7 7h.3M17 7h.3M12 12h.3M7 17h.3M17 17h.3',
  sliders:'M3 6h4m4 0h10M3 17h11m4 0h3M7 4h4v4H7zM14 15h4v4h-4z',
  chevron:'M6 9l6 6 6-6',plus:'M4 12h16M12 4v16',chip:'M5 5h14v14H5zM9 9h6v6H9zM9 2v3m6-3v3M9 19v3m6-3v3M2 9h3m-3 6h3M19 9h3m-3 6h3',
  spark:'M10 4q0 8-8 9 8 1 8 9 1-8 9-9-8-1-9-9z M18 2v6m-3-3h6',
  arrow:'M3 12h17m-7-7 7 7-7 7',view:'M8 3H3v5m13-5h5v5M3 16v5h5m13-5v5h-5M8 12h8m-4-4v8',
  queue:'M3 6h2m4 0h12M3 12h2m4 0h12M3 18h2m4 0h12',
  folder:'M3 19V5h7l2 3h9v11H3zM4 11h16',
  broom:'M5 10l9-2 6 10-15 3-3-3z M9 9l-1-6M5 15l12-2M9 15l2 5',
  play:'M6 4l13 8-13 8z',pause:'M8 5v14m8-14v14',stop:'M5 5h14v14H5z',
  log:'M5 3h14v18H5zM9 8h6m-6 4h6m-6 4h3',
  edit:'M4 20l1-5L17 3l4 4L9 19z M14 6l4 4',music:'M10 17V5l10-2v12M10 17a3.5 3 0 1 1-7 0 3.5 3 0 1 1 7 0M20 15a3 2.8 0 1 1-6 0 3 2.8 0 1 1 6 0',
  video:'M3 6h13v12H3zM16 10l5-3v10l-5-3',
  check:'M4 12l5 5L20 6',clock:'M21 12a9 9 0 1 1-18 0 9 9 0 1 1 18 0 M12 7v5l3 2'
};
function icon(name){return '<svg aria-hidden="true" viewBox="0 0 24 24"><path d="'+glyphs[name]+'"/></svg>'}
document.querySelectorAll('[data-i]').forEach(i=>i.innerHTML=icon(i.dataset.i));
