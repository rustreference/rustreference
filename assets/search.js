// rustreference search box. The index is loaded on first use from static/search-index.js
// (a plain script, so it also works when the site is opened from file://).
(function () {
  "use strict";
  var root = window.RR_ROOT || "";
  var loading = false;
  var input, box, results = [], sel = -1;

  function load(cb) {
    if (window.RR_INDEX) return cb();
    if (loading) { setTimeout(function () { load(cb); }, 50); return; }
    loading = true;
    var s = document.createElement("script");
    s.src = root + "static/search-index.js";
    s.onload = function () { cb(); };
    document.head.appendChild(s);
  }

  function esc(t) {
    return t.replace(/[&<>"]/g, function (c) {
      return { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c];
    });
  }

  // Entries: [name, path, kind, url]. Scoring favours exact names, then prefixes,
  // then path matches; shorter paths and std win ties.
  function search(q) {
    q = q.trim().toLowerCase();
    if (!q) return [];
    var parts = q.split(/\s+|::/).filter(Boolean);
    var last = parts[parts.length - 1];
    var out = [];
    var idx = window.RR_INDEX || [];
    for (var i = 0; i < idx.length; i++) {
      var e = idx[i];
      var name = e[0].toLowerCase(), path = e[1].toLowerCase();
      var score;
      if (name === last) score = 0;
      else if (name.indexOf(last) === 0) score = 10;
      else if (name.indexOf(last) >= 0) score = 20;
      else if (path.indexOf(q) >= 0) score = 30;
      else continue;
      var ok = true;
      for (var j = 0; j < parts.length - 1; j++) if (path.indexOf(parts[j]) < 0) { ok = false; break; }
      if (!ok) continue;
      if (path.indexOf(q) >= 0) score -= 5;
      if (path.indexOf("std::") !== 0 && e[2] !== "page") score += 3;
      score += path.length / 100;
      out.push([score, e]);
    }
    out.sort(function (a, b) { return a[0] - b[0]; });
    return out.slice(0, 40).map(function (x) { return x[1]; });
  }

  function render() {
    if (!results.length) {
      box.innerHTML = input.value.trim() ? '<div class="none">No results</div>' : "";
      box.style.display = input.value.trim() ? "block" : "none";
      return;
    }
    var h = "";
    for (var i = 0; i < results.length; i++) {
      var e = results[i];
      h += '<a href="' + root + e[3] + '"' + (i === sel ? ' class="sel"' : "") + '><span class="k">' +
        esc(e[2]) + '</span><span class="p">' + esc(e[1]) + "</span></a>";
    }
    box.innerHTML = h;
    box.style.display = "block";
  }

  function update() {
    load(function () { results = search(input.value); sel = results.length ? 0 : -1; render(); });
  }

  document.addEventListener("DOMContentLoaded", function () {
    input = document.getElementById("rr-search-input");
    box = document.getElementById("rr-search-results");
    if (!input) return;
    input.addEventListener("focus", function () { load(function () {}); });
    input.addEventListener("input", update);
    input.addEventListener("keydown", function (ev) {
      if (ev.key === "ArrowDown") { sel = Math.min(sel + 1, results.length - 1); render(); ev.preventDefault(); }
      else if (ev.key === "ArrowUp") { sel = Math.max(sel - 1, 0); render(); ev.preventDefault(); }
      else if (ev.key === "Enter" && sel >= 0 && results[sel]) { location.href = root + results[sel][3]; }
      else if (ev.key === "Escape") { box.style.display = "none"; input.blur(); }
    });
    document.addEventListener("click", function (ev) {
      if (!box.contains(ev.target) && ev.target !== input) box.style.display = "none";
    });
    document.addEventListener("keydown", function (ev) {
      if ((ev.key === "s" || ev.key === "/") && document.activeElement !== input &&
          !/INPUT|TEXTAREA/.test(document.activeElement.tagName)) { input.focus(); ev.preventDefault(); }
    });
  });
})();
