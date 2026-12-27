"use strict";
/* sendvet 桌面版前端：纯 HTML/CSS/JS，没有构建工具。
 *
 * 它只做展示。真正的体检由 Rust 侧调用打包的 sendvet CLI sidecar
 * （sendvet check <文件> --json）完成，报告里的中文说明
 * （message_zh / fix_zh）直接来自 CLI，这里不自己编检查结论。
 * CLI 不回显敏感值，所以这里也没有敏感值可漏。
 */

var tauri = window.__TAURI__ || null;
var invoke = tauri && tauri.core && tauri.core.invoke;
var listen = tauri && tauri.event && tauri.event.listen;

var $ = function (id) { return document.getElementById(id); };
var busy = false;
var lastDropKey = "";
var lastDropAt = 0;

var SEV_RANK = { critical: 0, high: 1, warn: 2, info: 3 };
var SEV_LABEL = {
  critical: "严重",
  high: "高危",
  warn: "警告",
  info: "提示"
};

function escapeHtml(s) {
  return String(s == null ? "" : s)
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

function fileNameOf(path) {
  var parts = String(path).split(/[\\/]/);
  return parts[parts.length - 1] || String(path);
}

function setStatus(html) {
  $("status").innerHTML = html || "";
}

function exitExplanation(code, hasWarn) {
  if (code === 0) {
    return hasWarn
      ? "没有达到拦截线（默认拦「高危」及以上），但上面有警告项，发之前看一眼。"
      : "没有查到达到拦截线的问题，自动流程可以直接放行。";
  }
  if (code === 1) {
    return "查到了高危项——先别发，处理干净再说。脚本/agent 遇到这个码应该中止发送。";
  }
  if (code === 2) {
    return "没查成：文件不支持、读不了，或者用法不对。PDF 和老式 .doc/.xls/.ppt 不在检查范围。";
  }
  return "检查程序异常退出（没有拿到退出码），这份报告不可信，请重试。";
}

function verdictOf(report, findings) {
  if (report && report.verdict) return report.verdict;
  var hasHigh = findings.some(function (f) {
    return f.severity === "critical" || f.severity === "high";
  });
  if (hasHigh) return "do-not-send";
  if (findings.some(function (f) { return f.severity === "warn"; })) return "review";
  return "clean";
}

function verdictView(verdict) {
  if (verdict === "do-not-send") {
    return {
      cls: "block", ico: "✕",
      title: "先别发 — 查到了高危项",
      desc: "下面标红的这些，大概率是你不打算让收件人看到的东西。处理完再拖进来复检一次。"
    };
  }
  if (verdict === "review") {
    return {
      cls: "review", ico: "!",
      title: "看一眼再发 — 有警告项",
      desc: "没有高危项，但有几处值得你确认：可能是正常内容，也可能是顺手带出去的。"
    };
  }
  return {
    cls: "clean", ico: "✓",
    title: "没查到隐藏内容",
    desc: "这一轮检查是干净的。注意：这不等于绝对安全——文件正文内容本身没有检查，发送前仍请确认来源与收件人。"
  };
}

function findingHtml(f) {
  var sev = SEV_LABEL[f.severity] ? f.severity : "info";
  var msg = f.message_zh || f.message || f.code || "（CLI 没有给出说明）";
  var fix = f.fix_zh || f.fix || "";
  var whereBits = [];
  if (f.code) whereBits.push(f.code);
  if (typeof f.count === "number") whereBits.push("×" + f.count);
  if (f.location) whereBits.push("位置：" + f.location);
  return (
    '<div class="finding">' +
      '<div class="finding-top">' +
        '<span class="sev ' + sev + '">' + escapeHtml(SEV_LABEL[sev]) + "</span>" +
        "<div>" +
          "<h4>" + escapeHtml(msg) + "</h4>" +
          (whereBits.length
            ? '<p class="where">' + escapeHtml(whereBits.join(" · ")) + "</p>"
            : "") +
        "</div>" +
      "</div>" +
      (fix
        ? '<p class="fix"><b>怎么处理：</b>' + escapeHtml(fix) + "</p>"
        : "") +
    "</div>"
  );
}

function renderReport(result) {
  var report = result.report || null;
  if (!report && result.stdout) {
    try { report = JSON.parse(result.stdout); } catch (e) { report = null; }
  }

  var card = document.createElement("article");
  card.className = "report";

  var head =
    '<div class="report-head">' +
      '<h3 class="report-file">' + escapeHtml(fileNameOf(result.path)) + "</h3>" +
      '<p class="report-meta">' + escapeHtml(result.path) + "</p>" +
    "</div>";

  if (!report) {
    /* 退出码 2 一类：CLI 没给 JSON，只给了 stderr 说明。原样展示，
       不猜结论。 */
    var reason = (result.stderr || "").trim() ||
      "检查程序没有给出报告，也没有说明原因。";
    card.innerHTML =
      head +
      '<div class="verdict error"><span class="v-ico" aria-hidden="true">?</span>' +
        "<div><h3>没查成</h3><p>这个文件没能完成体检，所以没有「能发/不能发」的结论。</p></div>" +
      "</div>" +
      '<div class="stderr-box">' + escapeHtml(reason) + "</div>" +
      '<div class="report-foot"><div class="exit-row">' +
        '<span class="exit-code">exit ' + escapeHtml(result.exit_code) + "</span>" +
        "<span>" + escapeHtml(exitExplanation(result.exit_code, false)) + "</span>" +
      "</div></div>";
    return card;
  }

  var findings = Array.isArray(report.findings) ? report.findings.slice() : [];
  findings.sort(function (a, b) {
    var ra = SEV_RANK[a.severity] != null ? SEV_RANK[a.severity] : 9;
    var rb = SEV_RANK[b.severity] != null ? SEV_RANK[b.severity] : 9;
    return ra - rb;
  });

  var nHigh = findings.filter(function (f) {
    return f.severity === "critical" || f.severity === "high";
  }).length;
  var nWarn = findings.filter(function (f) { return f.severity === "warn"; }).length;
  var nInfo = findings.filter(function (f) { return f.severity === "info"; }).length;
  var view = verdictView(verdictOf(report, findings));

  var metaBits = [];
  if (report.kind) metaBits.push(String(report.kind).toUpperCase() + " 文件");
  if (typeof report.parts === "number") metaBits.push("共 " + report.parts + " 个部件");
  if (report.version) metaBits.push("sendvet " + report.version);
  metaBits.push("只读检查 · 原文件未修改 · 敏感值不回显");

  var findingsHtml = findings.length
    ? '<div class="findings">' + findings.map(findingHtml).join("") + "</div>"
    : '<p class="no-findings">所有检查项都干净：没有隐藏表/隐藏页、修订、批注、备注、宏、嵌入对象等残留。</p>';

  card.innerHTML =
    head.replace(
      '<p class="report-meta">',
      '<p class="report-meta">' + escapeHtml(metaBits.join(" · ")) + "<br>"
    ) +
    '<div class="verdict ' + view.cls + '">' +
      '<span class="v-ico" aria-hidden="true">' + view.ico + "</span>" +
      "<div><h3>" + escapeHtml(view.title) + "</h3>" +
      "<p>" + escapeHtml(view.desc) + "</p></div>" +
    "</div>" +
    '<div class="counts">' +
      '<div class="count c-red"><b>' + nHigh + "</b><span>高危项</span></div>" +
      '<div class="count c-amber"><b>' + nWarn + "</b><span>警告项</span></div>" +
      '<div class="count c-green"><b>' + (nInfo > 0 ? nInfo : "✓") + "</b><span>" +
        (nInfo > 0 ? "提示项" : "其余检查通过") + "</span></div>" +
    "</div>" +
    findingsHtml +
    '<div class="report-foot">' +
      '<div class="exit-row">' +
        '<span class="exit-code">exit ' + escapeHtml(result.exit_code) + "</span>" +
        "<span>" + escapeHtml(exitExplanation(result.exit_code, nWarn > 0)) + "</span>" +
      "</div>" +
      '<button type="button" class="json-btn" aria-expanded="false">{ } 查看原始 JSON 报告</button>' +
      '<div class="json-box"><pre></pre>' +
        '<button type="button" class="copy-btn">复制 JSON</button>' +
      "</div>" +
    "</div>";

  var rawJson = (result.stdout || "").trim() || JSON.stringify(report, null, 2);
  card.querySelector(".json-box pre").textContent = rawJson;

  var jsonBtn = card.querySelector(".json-btn");
  var jsonBox = card.querySelector(".json-box");
  jsonBtn.addEventListener("click", function () {
    var open = jsonBox.classList.toggle("open");
    jsonBtn.setAttribute("aria-expanded", String(open));
    jsonBtn.textContent = open ? "{ } 收起原始 JSON 报告" : "{ } 查看原始 JSON 报告";
  });

  var copyBtn = card.querySelector(".copy-btn");
  copyBtn.addEventListener("click", function () {
    function done() {
      copyBtn.textContent = "✓ 已复制";
      setTimeout(function () { copyBtn.textContent = "复制 JSON"; }, 1600);
    }
    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(rawJson).then(done, function () {
        copyBtn.textContent = "复制失败，请手动选中上面的文本复制";
      });
    } else {
      copyBtn.textContent = "这个环境不支持一键复制，请手动选中上面的文本复制";
    }
  });

  return card;
}

function renderErrorCard(path, message) {
  var card = document.createElement("article");
  card.className = "report";
  card.innerHTML =
    '<div class="report-head">' +
      '<h3 class="report-file">' + escapeHtml(fileNameOf(path)) + "</h3>" +
      '<p class="report-meta">' + escapeHtml(path) + "</p>" +
    "</div>" +
    '<div class="verdict error"><span class="v-ico" aria-hidden="true">?</span>' +
      "<div><h3>没查成</h3><p>体检没有跑起来，所以没有结论。原因在下面。</p></div>" +
    "</div>" +
    '<div class="stderr-box">' + escapeHtml(message) + "</div>";
  return card;
}

function prependCard(card) {
  var box = $("reports");
  box.insertBefore(card, box.firstChild);
  $("emptyState").hidden = true;
  $("clearBtn").hidden = false;
}

/* 逐个检查：拖进来几个就查几个，顺序执行，不并发轰炸。 */
function processFiles(paths) {
  if (!paths || !paths.length) return;
  if (!invoke) {
    setStatus("现在是浏览器预览模式，没有桌面版的检查程序，查不了真文件。请用打包好的 sendvet App 打开。");
    return;
  }
  if (busy) {
    setStatus("正在体检上一个文件，稍等一下再拖。");
    return;
  }
  busy = true;
  $("pickBtn").disabled = true;

  var queue = paths.slice();
  function next() {
    if (!queue.length) {
      busy = false;
      $("pickBtn").disabled = false;
      setStatus("体检完成。原文件没有被修改。");
      return;
    }
    var path = queue.shift();
    setStatus(
      '<span class="spin" aria-hidden="true"></span>正在体检 ' +
        escapeHtml(fileNameOf(path)) + " …"
    );
    invoke("check_file", { path: path }).then(
      function (result) {
        prependCard(renderReport(result));
        next();
      },
      function (err) {
        prependCard(renderErrorCard(path, String(err)));
        next();
      }
    );
  }
  next();
}

/* Rust 侧转发的拖拽事件和 Tauri 内置事件可能都到，靠路径+时间去重。 */
function onDropped(paths) {
  if (!Array.isArray(paths) || !paths.length) return;
  var key = paths.join("\n");
  var now = Date.now();
  if (key === lastDropKey && now - lastDropAt < 1000) return;
  lastDropKey = key;
  lastDropAt = now;
  processFiles(paths);
}

function init() {
  $("pickBtn").addEventListener("click", function () {
    if (!invoke) {
      setStatus("现在是浏览器预览模式，选文件体检要在桌面版 App 里用。");
      return;
    }
    invoke("pick_file").then(
      function (path) {
        if (path) processFiles([path]);
      },
      function (err) {
        setStatus("打开选文件窗口失败：" + escapeHtml(String(err)));
      }
    );
  });

  $("clearBtn").addEventListener("click", function () {
    $("reports").innerHTML = "";
    $("emptyState").hidden = false;
    $("clearBtn").hidden = true;
    setStatus("");
  });

  if (listen) {
    var on = function (name, handler) {
      /* listen() 返回 Promise；某个事件名在当前平台不存在时
         静默忽略，别让它变成未处理的 rejection。 */
      var p = listen(name, handler);
      if (p && p.catch) p.catch(function () {});
    };
    on("sendvet://file-dropped", function (event) {
      onDropped(event.payload);
    });
    on("sendvet://drag-state", function (event) {
      $("dropZone").classList.toggle("dragging", !!event.payload);
    });
    /* 兜底：万一某个平台只发内置拖拽事件。 */
    on("tauri://drag-drop", function (event) {
      if (event.payload && Array.isArray(event.payload.paths)) {
        onDropped(event.payload.paths);
      }
    });
    on("tauri://drag-enter", function () {
      $("dropZone").classList.add("dragging");
    });
    on("tauri://drag-leave", function () {
      $("dropZone").classList.remove("dragging");
    });
  }

  /* 浏览器预览时别让拖放把页面导航走。桌面版里 OS 拖拽由 Rust 侧接管。 */
  ["dragenter", "dragover", "dragleave", "drop"].forEach(function (name) {
    window.addEventListener(name, function (e) { e.preventDefault(); });
  });

  if (!invoke) {
    setStatus("提示：这是浏览器预览，界面长这样；真体检请用桌面版 App（拖文件进来即可）。");
  }
}

document.addEventListener("DOMContentLoaded", init);
