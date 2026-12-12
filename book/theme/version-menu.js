// Line switcher for the multi-line documentation site (PLAN.md §7.2).
//
// Each RavenDB line's guide is built into its own folder (`<site>/<line>/`). This script
// reads the list of lines that `cargo xtask docs site` writes at the site root and puts a
// menu in the page header that switches lines, staying on the current page when the other
// line has it. Pages of a line whose status is `eol` get an "unsupported line" banner.
//
// The list is read from `versions.json`. Browsers don't let pages opened from disk
// (`file://`) fetch files, so the same data is also written to `versions.js`, which is
// loaded with a script element there. Without either file (e.g. under `mdbook serve` or
// `cargo xtask docs check`) the page simply has no menu.
(function () {
    "use strict";

    // `path_to_root` is defined by the page template: the relative path from this page to
    // the root of this line's guide ("" for top-level pages). 404.html sets a <base> to the
    // line's site-url instead, which document.baseURI takes into account.
    var toRoot = typeof path_to_root === "string" ? path_to_root : "";
    var bookRoot = new URL(toRoot || "./", document.baseURI);
    var siteRoot = new URL("../", bookRoot);
    var isFile = window.location.protocol === "file:";

    function loadVersions(callback) {
        if (window.RAVENDB_DOCS_VERSIONS) {
            callback(window.RAVENDB_DOCS_VERSIONS);
            return;
        }
        var viaScript = function () {
            var script = document.createElement("script");
            script.src = new URL("versions.js", siteRoot).href;
            script.onload = function () {
                if (window.RAVENDB_DOCS_VERSIONS) {
                    callback(window.RAVENDB_DOCS_VERSIONS);
                }
            };
            script.onerror = function () {
                console.info("version menu: no versions.js at the site root");
            };
            document.head.appendChild(script);
        };
        if (isFile || typeof fetch !== "function") {
            viaScript();
            return;
        }
        fetch(new URL("versions.json", siteRoot).href, { cache: "no-cache" })
            .then(function (response) {
                if (!response.ok) {
                    throw new Error("HTTP " + response.status);
                }
                return response.json();
            })
            .then(callback, viaScript);
    }

    function lineRoot(line) {
        return new URL(line.path, siteRoot);
    }

    // This page's path relative to the root of its line's guide, e.g. "client-api/session.html".
    function currentPage() {
        var path = decodeURI(window.location.pathname);
        var root = decodeURI(bookRoot.pathname);
        var page = path.indexOf(root) === 0 ? path.slice(root.length) : "";
        return page === "" || page.charAt(page.length - 1) === "/" ? page + "index.html" : page;
    }

    // Where switching to `line` should go: the same page when that line has it, else its start.
    function targetFor(line) {
        var page = currentPage();
        var hasPage = !Array.isArray(line.pages) || line.pages.indexOf(page) >= 0;
        var url = new URL(hasPage ? page : "index.html", lineRoot(line));
        if (hasPage) {
            url.hash = window.location.hash;
        }
        if (!isFile && !hasPage) {
            url = lineRoot(line);
        }
        return url.href;
    }

    function el(tag, attributes, text) {
        var node = document.createElement(tag);
        Object.keys(attributes || {}).forEach(function (name) {
            node.setAttribute(name, attributes[name]);
        });
        if (text) {
            node.textContent = text;
        }
        return node;
    }

    function icon(id) {
        var node = document.getElementById(id);
        var span = el("span", { "aria-hidden": "true" });
        span.innerHTML = node ? node.innerHTML : "";
        return span;
    }

    function pill(text, tone) {
        var tones = {
            neutral: "bg-raven-100 text-raven-600 dark:bg-raven-800 dark:text-raven-300",
            accent: "bg-petrol-50 text-petrol-700 ring-1 ring-petrol-200 dark:bg-petrol-950 dark:text-petrol-200 dark:ring-petrol-800",
            warn: "bg-amber-50 text-amber-800 ring-1 ring-amber-200 dark:bg-amber-950 dark:text-amber-200 dark:ring-amber-800"
        };
        return el("span", { class: "rounded-full px-1.5 py-px text-[0.6875rem] font-medium " + tones[tone] }, text);
    }

    function renderMenu(data, current) {
        var slot = document.getElementById("rdb-version-slot");
        if (!slot || document.getElementById("rdb-version-menu")) {
            return;
        }
        var menu = el("div", { id: "rdb-version-menu", class: "relative" });

        var button = el("button", {
            id: "rdb-version-button",
            type: "button",
            class: "inline-flex h-8 items-center gap-1.5 rounded-full bg-raven-100 pr-2.5 pl-3 text-[0.8125rem] font-medium text-raven-700 transition-colors hover:bg-raven-200 hover:text-raven-900 aria-expanded:bg-raven-200 dark:bg-raven-900 dark:text-raven-200 dark:hover:bg-raven-800 dark:hover:text-white dark:aria-expanded:bg-raven-800",
            "aria-haspopup": "menu",
            "aria-expanded": "false",
            "aria-controls": "rdb-version-list",
            title: "Switch to the guide for another RavenDB line"
        });
        button.appendChild(el("span", { class: "max-sm:hidden" }, "RavenDB "));
        button.appendChild(document.createTextNode(current.line));
        var chevron = icon("rdb-icon-chevron");
        chevron.className = "text-[0.6rem] text-raven-500 dark:text-raven-400";
        button.appendChild(chevron);

        var list = el("div", {
            id: "rdb-version-list",
            role: "menu",
            "aria-labelledby": "rdb-version-button",
            class: "absolute left-0 z-50 mt-2 w-72 rounded-xl bg-white p-1.5 shadow-lg ring-1 ring-raven-900/10 dark:bg-raven-925 dark:ring-white/10"
        });
        list.hidden = true;
        list.appendChild(el("p", { class: "px-3 pt-1.5 pb-2 text-[0.75rem] text-raven-500 dark:text-raven-400" },
            "Pick the line that matches your server."));

        data.lines.forEach(function (line) {
            var isCurrent = line === current;
            var item = el("a", {
                role: "menuitem",
                href: targetFor(line),
                class: "group flex items-start gap-3 rounded-lg px-3 py-2 outline-none hover:bg-raven-50 focus-visible:bg-raven-50 dark:hover:bg-raven-900 dark:focus-visible:bg-raven-900"
            });
            if (isCurrent) {
                item.setAttribute("aria-current", "page");
            }
            var text = el("span", { class: "flex min-w-0 flex-1 flex-col" });
            var title = el("span", { class: "flex items-center gap-2 text-[0.875rem] font-semibold text-raven-900 dark:text-raven-100" });
            title.appendChild(document.createTextNode("RavenDB " + line.line));
            if (line.kind) {
                title.appendChild(pill(line.kind, "neutral"));
            }
            if (line.line === data.latest) {
                title.appendChild(pill("Latest", "accent"));
            }
            if (line.status === "eol") {
                title.appendChild(pill("Unsupported", "warn"));
            }
            text.appendChild(title);
            if (line.version) {
                text.appendChild(el("span", { class: "mt-0.5 font-mono text-[0.75rem] text-raven-500 dark:text-raven-400" },
                    "ravendb-client " + line.version));
            }
            item.appendChild(text);
            var check = icon("rdb-icon-check");
            check.className = "mt-1 text-[0.75rem] text-petrol-600 dark:text-petrol-300" + (isCurrent ? "" : " invisible");
            item.appendChild(check);
            list.appendChild(item);
        });

        menu.appendChild(button);
        menu.appendChild(list);
        slot.appendChild(menu);

        var items = Array.prototype.slice.call(list.querySelectorAll("[role=menuitem]"));
        function setOpen(open, focusItem) {
            list.hidden = !open;
            button.setAttribute("aria-expanded", String(open));
            if (open && focusItem !== undefined && items[focusItem]) {
                items[focusItem].focus();
            }
        }
        button.addEventListener("click", function () {
            setOpen(list.hidden, list.hidden ? Math.max(0, data.lines.indexOf(current)) : undefined);
        });
        button.addEventListener("keydown", function (e) {
            if (e.key === "ArrowDown" || e.key === "ArrowUp") {
                e.preventDefault();
                setOpen(true, e.key === "ArrowDown" ? 0 : items.length - 1);
            }
        });
        list.addEventListener("keydown", function (e) {
            var index = items.indexOf(document.activeElement);
            if (e.key === "ArrowDown" || e.key === "ArrowUp") {
                e.preventDefault();
                var step = e.key === "ArrowDown" ? 1 : -1;
                items[(index + step + items.length) % items.length].focus();
            } else if (e.key === "Home" || e.key === "End") {
                e.preventDefault();
                items[e.key === "Home" ? 0 : items.length - 1].focus();
            } else if (e.key === "Escape") {
                e.preventDefault();
                e.stopPropagation();
                setOpen(false);
                button.focus();
            } else if (e.key === "Tab") {
                setOpen(false);
            }
        });
        document.addEventListener("click", function (e) {
            if (!list.hidden && !menu.contains(e.target)) {
                setOpen(false);
            }
        });
        // Coming back with the Back button can restore the page with the menu open.
        window.addEventListener("pageshow", function () { setOpen(false); });

        var api = document.getElementById("rdb-api-link");
        if (api && current.api) {
            api.href = new URL(current.api, siteRoot).href;
        }
    }

    function renderEolBanner(data, current) {
        var slot = document.getElementById("rdb-banner");
        if (!slot || document.getElementById("rdb-eol-banner")) {
            return;
        }
        var banner = el("div", {
            id: "rdb-eol-banner",
            role: "note",
            class: "mb-8 max-w-[44rem] rounded-lg bg-amber-50 px-4 py-3 text-[0.875rem] leading-relaxed text-amber-900 ring-1 ring-amber-200 dark:bg-amber-950/60 dark:text-amber-100 dark:ring-amber-900"
        });
        banner.appendChild(el("strong", { class: "font-semibold" }, "This line is no longer supported. "));
        var text = "This guide is for RavenDB " + current.line + ", which RavenDB no longer supports";
        text += current.end_of_support ? " (support ended on " + current.end_of_support + "). " : ". ";
        banner.appendChild(document.createTextNode(text));
        var latest = data.lines.filter(function (line) { return line.line === data.latest; })[0];
        if (latest && latest !== current) {
            banner.appendChild(el("a", {
                href: targetFor(latest),
                class: "font-semibold underline underline-offset-2"
            }, "Read the " + latest.line + " guide"));
            banner.appendChild(document.createTextNode("."));
        }
        slot.appendChild(banner);
    }

    function render(data) {
        if (!data || !Array.isArray(data.lines)) {
            return;
        }
        var here = bookRoot.href;
        var current = data.lines.filter(function (line) { return lineRoot(line).href === here; })[0];
        if (!current) {
            return;
        }
        renderMenu(data, current);
        if (current.status === "eol") {
            renderEolBanner(data, current);
        }
    }

    function start() {
        loadVersions(render);
    }

    if (document.readyState === "loading") {
        document.addEventListener("DOMContentLoaded", start);
    } else {
        start();
    }
})();
