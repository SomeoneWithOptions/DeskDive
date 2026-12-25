(function () {
  "use strict";

  // 4-tab install box switcher
  document.querySelectorAll("[data-install-tabs]").forEach(function (root) {
    var tabs = Array.prototype.slice.call(root.querySelectorAll('[role="tab"]'));
    var panels = Array.prototype.slice.call(root.querySelectorAll('[role="tabpanel"]'));

    function activate(targetId) {
      tabs.forEach(function (tab) {
        var active = tab.getAttribute("aria-controls") === targetId;
        tab.setAttribute("aria-selected", active ? "true" : "false");
        tab.setAttribute("tabindex", active ? "0" : "-1");
      });
      panels.forEach(function (panel) {
        if (panel.id === targetId) {
          panel.removeAttribute("hidden");
        } else {
          panel.setAttribute("hidden", "");
        }
      });
    }

    tabs.forEach(function (tab, index) {
      tab.addEventListener("click", function () {
        activate(tab.getAttribute("aria-controls"));
      });
      tab.addEventListener("keydown", function (ev) {
        var next = null;
        if (ev.key === "ArrowRight") next = tabs[(index + 1) % tabs.length];
        if (ev.key === "ArrowLeft") next = tabs[(index - 1 + tabs.length) % tabs.length];
        if (next) {
          ev.preventDefault();
          next.focus();
          activate(next.getAttribute("aria-controls"));
        }
      });
    });
  });

  // Accessible copy buttons
  document.querySelectorAll("[data-copy-target]").forEach(function (btn) {
    var defaultLabel = btn.textContent;
    btn.addEventListener("click", function () {
      var target = document.getElementById(btn.getAttribute("data-copy-target"));
      if (!target) return;
      var text = target.textContent.trim();
      var done = function () {
        btn.textContent = btn.getAttribute("data-copied-label") || "Copied";
        btn.setAttribute("data-copied", "true");
        window.setTimeout(function () {
          btn.textContent = defaultLabel;
          btn.removeAttribute("data-copied");
        }, 1800);
      };
      if (navigator.clipboard && navigator.clipboard.writeText) {
        navigator.clipboard.writeText(text).then(done).catch(function () {});
      }
    });
  });

  // Reserved 16:9 launch video stage preview toggle (HUD wireframe <-> live X11 GIF)
  var toggleBtn = document.getElementById("stage-preview-toggle");
  var hudView = document.getElementById("stage-hud-view");
  var gifView = document.getElementById("stage-gif-view");
  if (toggleBtn && hudView && gifView) {
    toggleBtn.addEventListener("click", function () {
      var showingGif = !gifView.hasAttribute("hidden");
      if (showingGif) {
        gifView.setAttribute("hidden", "");
        hudView.removeAttribute("hidden");
        toggleBtn.textContent = toggleBtn.getAttribute("data-gif-label") || "Show X11 capture GIF";
      } else {
        hudView.setAttribute("hidden", "");
        gifView.removeAttribute("hidden");
        toggleBtn.textContent = toggleBtn.getAttribute("data-hud-label") || "Show HUD frame";
      }
    });
  }

  // Client-side BYOM budget calculator (/skydive-cost-math/)
  document.querySelectorAll("[data-cost-calc]").forEach(function (root) {
    var presets = {
      local: { inRate: 0, outRate: 0, inTok: 2000, outTok: 350, calls: 30, sessions: 40 },
      planner: { inRate: 0.28, outRate: 0.42, inTok: 2000, outTok: 350, calls: 30, sessions: 40 },
      heavy: { inRate: 1.5, outRate: 6.0, inTok: 4000, outTok: 500, calls: 40, sessions: 40 }
    };

    function getInput(name) {
      return root.querySelector('[data-calc="' + name + '"]');
    }

    function num(name) {
      var el = getInput(name);
      if (!el) return 0;
      var v = parseFloat(el.value);
      return Number.isFinite(v) && v >= 0 ? v : 0;
    }

    function formatUsd(v) {
      if (v === 0) return "$0.00";
      if (v < 0.1) return "$" + v.toFixed(4);
      return "$" + v.toFixed(2);
    }

    function recalc() {
      var inRate = num("inRate");
      var outRate = num("outRate");
      var inTok = num("inTok");
      var outTok = num("outTok");
      var calls = num("calls");
      var sessions = num("sessions");

      var perCall = (inTok * inRate + outTok * outRate) / 1000000;
      var sessionUsd = perCall * calls;
      var monthlyUsd = sessionUsd * sessions;
      var capMicro = sessionUsd === 0 ? 0 : Math.round(sessionUsd * 2 * 1000000);

      var sEl = root.querySelector('[data-out="session"]');
      var mEl = root.querySelector('[data-out="monthly"]');
      var cEl = root.querySelector('[data-out="cap"]');
      var tEl = root.querySelector('[data-out="toml"]');
      if (sEl) sEl.textContent = formatUsd(sessionUsd);
      if (mEl) mEl.textContent = formatUsd(monthlyUsd);
      if (cEl) cEl.textContent = capMicro.toLocaleString("en-US");
      if (tEl) {
        tEl.textContent =
          "[control]\n" +
          (capMicro === 0 ? "# 0 = free local routes only\n" : "# Example 2x session buffer in micro-USD\n") +
          "max_session_micro_usd = " +
          capMicro;
      }
    }

    root.querySelectorAll("[data-calc]").forEach(function (el) {
      el.addEventListener("input", recalc);
    });

    var presetBtns = Array.prototype.slice.call(root.querySelectorAll("[data-preset]"));
    presetBtns.forEach(function (btn) {
      btn.addEventListener("click", function () {
        var key = btn.getAttribute("data-preset");
        var p = presets[key];
        if (!p) return;
        Object.keys(p).forEach(function (k) {
          var el = getInput(k);
          if (el) el.value = String(p[k]);
        });
        presetBtns.forEach(function (other) {
          other.setAttribute("aria-pressed", other === btn ? "true" : "false");
        });
        recalc();
      });
    });

    recalc();
  });
})();
