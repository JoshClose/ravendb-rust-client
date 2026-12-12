// Line switcher for the multi-line documentation site (PLAN.md §7.2).
//
// Each RavenDB line's guide is built into its own folder (`<site>/<line>/`). This script
// reads the list of lines that `cargo xtask docs site` writes at the site root and puts a
// menu in the page header that switches lines, staying on the current page when the other
// line has it. Pages of a line whose status is `eol` get an "unsupported line" callout.
//
// The menu is a Tailwind Plus dropdown (`<el-dropdown>`, from elements.js); see README.md.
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

    function icon(id, className) {
        var node = document.getElementById(id);
        var span = el("span", { "aria-hidden": "true", class: className || "" });
        span.innerHTML = node ? node.innerHTML : "";
        return span;
    }

    var badgeTones = {
        neutral: "bg-raven-50 text-raven-600 inset-ring-raven-500/10 dark:bg-raven-400/10 dark:text-raven-400 dark:inset-ring-raven-400/20",
        accent: "bg-petrol-50 text-petrol-700 inset-ring-petrol-700/10 dark:bg-petrol-400/10 dark:text-petrol-300 dark:inset-ring-petrol-400/30",
        warn: "bg-amber-50 text-amber-800 inset-ring-amber-600/20 dark:bg-amber-400/10 dark:text-amber-500 dark:inset-ring-amber-400/20"
    };

    function badge(text, tone) {
        return el("span", {
            class: "inline-flex items-center rounded-full px-1.5 py-0.5 text-xs font-medium inset-ring " + badgeTones[tone]
        }, text);
    }

    function badges(data, line) {
        var list = [];
        if (line.kind) {
            list.push(badge(line.kind, "neutral"));
        }
        if (line.line === data.latest) {
            list.push(badge("Latest", "accent"));
        }
        if (line.status === "eol") {
            list.push(badge("Unsupported", "warn"));
        }
        return list;
    }

    // The header menu (from the sm breakpoint).
    function renderMenu(data, current) {
        var slot = document.getElementById("rdb-version-slot");
        if (!slot || slot.firstChild) {
            return;
        }
        var dropdown = el("el-dropdown", { class: "relative flex" });

        var button = el("button", {
            type: "button",
            class: "inline-flex items-center gap-x-1 rounded-lg py-1.5 whitespace-nowrap pr-2 pl-3 text-sm font-medium text-raven-700 ring-1 ring-raven-200 hover:ring-raven-300 dark:bg-raven-800/75 dark:text-raven-300 dark:ring-white/5 dark:ring-inset dark:hover:bg-raven-700/40 dark:hover:ring-raven-500",
            "aria-label": "RavenDB " + current.line + ": switch to another line's guide"
        });
        button.appendChild(document.createTextNode("RavenDB " + current.line));
        button.appendChild(icon("rdb-icon-chevron", "-mr-0.5 text-raven-400 dark:text-raven-500"));

        var menu = el("el-menu", {
            anchor: "bottom end",
            popover: "",
            class: "w-72 origin-top-right divide-y divide-raven-100 rounded-xl bg-white shadow-lg outline-1 outline-black/5 transition transition-discrete [--anchor-gap:--spacing(3)] data-closed:scale-95 data-closed:transform data-closed:opacity-0 data-enter:duration-100 data-enter:ease-out data-leave:duration-75 data-leave:ease-in dark:divide-white/10 dark:bg-raven-800 dark:shadow-none dark:-outline-offset-1 dark:outline-white/10"
        });
        var header = el("div", { class: "px-4 py-3" });
        header.appendChild(el("p", { class: "text-sm font-medium text-raven-900 dark:text-white" }, "Guides by RavenDB line"));
        header.appendChild(el("p", { class: "mt-0.5 text-sm text-raven-500 dark:text-raven-400" }, "Use the one that matches your server."));
        menu.appendChild(header);

        var items = el("div", { class: "py-1" });
        data.lines.forEach(function (line) {
            var isCurrent = line === current;
            var item = el("a", {
                href: targetFor(line),
                class: "group flex items-center gap-3 px-4 py-2.5 text-sm text-raven-700 focus:bg-raven-100 focus:text-raven-900 focus:outline-hidden dark:text-raven-300 dark:focus:bg-white/5 dark:focus:text-white"
            });
            if (isCurrent) {
                item.setAttribute("aria-current", "page");
            }
            var text = el("span", { class: "flex min-w-0 flex-auto flex-col" });
            var title = el("span", { class: "flex items-center gap-2 font-medium text-raven-900 dark:text-white" });
            title.appendChild(document.createTextNode("RavenDB " + line.line));
            badges(data, line).forEach(function (node) { title.appendChild(node); });
            text.appendChild(title);
            if (line.version) {
                text.appendChild(el("span", { class: "mt-0.5 font-mono text-xs text-raven-500 dark:text-raven-400" },
                    "ravendb-client " + line.version));
            }
            item.appendChild(text);
            item.appendChild(icon("rdb-icon-check",
                "flex-none text-petrol-600 dark:text-petrol-300" + (isCurrent ? "" : " invisible")));
            items.appendChild(item);
        });
        menu.appendChild(items);

        dropdown.appendChild(button);
        dropdown.appendChild(menu);
        slot.appendChild(dropdown);
    }

    // The same choice in the navigation drawer, below the sm breakpoint.
    function renderDrawerList(data, current) {
        var slot = document.getElementById("rdb-version-slot-mobile");
        if (!slot || slot.firstChild) {
            return;
        }
        slot.appendChild(el("h2", { class: "font-medium text-raven-900 dark:text-white" }, "RavenDB line"));
        var list = el("ul", { role: "list", class: "mt-2 space-y-2 border-l-2 border-raven-100 dark:border-raven-800" });
        data.lines.forEach(function (line) {
            var isCurrent = line === current;
            var li = el("li", { class: "relative" });
            var link = el("a", {
                href: targetFor(line),
                class: "flex w-full items-center gap-2 pl-3.5 before:pointer-events-none before:absolute before:top-1/2 before:-left-1 before:h-1.5 before:w-1.5 before:-translate-y-1/2 before:rounded-full " +
                    (isCurrent
                        ? "font-semibold text-petrol-600 before:bg-petrol-500 dark:text-petrol-300 dark:before:bg-petrol-300"
                        : "text-raven-500 before:hidden before:bg-raven-300 hover:text-raven-600 hover:before:block dark:text-raven-400 dark:before:bg-raven-700 dark:hover:text-raven-300")
            });
            if (isCurrent) {
                link.setAttribute("aria-current", "page");
            }
            link.appendChild(document.createTextNode("RavenDB " + line.line));
            badges(data, line).forEach(function (node) { link.appendChild(node); });
            li.appendChild(link);
            list.appendChild(li);
        });
        slot.appendChild(list);
    }

    // The template's warning callout, at the top of every page of an unsupported line.
    var warningIcon =
        '<svg aria-hidden="true" viewBox="0 0 32 32" fill="none" class="h-8 w-8 flex-none">' +
        '<defs><radialGradient id="rdb-warning-gradient" cx="0" cy="0" r="1" gradientUnits="userSpaceOnUse" gradientTransform="rotate(65.924 1.519 20.92) scale(25.7391)"><stop offset=".08" stop-color="#FDE68A" /><stop offset=".837" stop-color="#F59E0B" /></radialGradient>' +
        '<radialGradient id="rdb-warning-gradient-dark" cx="0" cy="0" r="1" gradientUnits="userSpaceOnUse" gradientTransform="matrix(0 24.5 -24.5 0 16 5.5)"><stop offset=".08" stop-color="#FDE68A" /><stop offset=".837" stop-color="#F59E0B" /></radialGradient></defs>' +
        '<g class="dark:hidden"><circle cx="20" cy="20" r="12" fill="url(#rdb-warning-gradient)" />' +
        '<path d="M3 16c0 7.18 5.82 13 13 13s13-5.82 13-13S23.18 3 16 3 3 8.82 3 16Z" fill-opacity="0.5" class="fill-amber-100 stroke-amber-900" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" />' +
        '<path d="m15.408 16.509-1.04-5.543a1.66 1.66 0 1 1 3.263 0l-1.039 5.543a.602.602 0 0 1-1.184 0Z" class="fill-amber-900 stroke-amber-900" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" />' +
        '<path d="M16 23a1 1 0 1 0 0-2 1 1 0 0 0 0 2Z" fill-opacity="0.5" class="fill-amber-100 stroke-amber-900" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" /></g>' +
        '<g class="hidden dark:inline"><path fill-rule="evenodd" clip-rule="evenodd" d="M2 16C2 8.268 8.268 2 16 2s14 6.268 14 14-6.268 14-14 14S2 23.732 2 16Zm11.386-4.85a2.66 2.66 0 1 1 5.228 0l-1.039 5.543a1.602 1.602 0 0 1-3.15 0l-1.04-5.543ZM16 20a2 2 0 1 0 0 4 2 2 0 0 0 0-4Z" fill="url(#rdb-warning-gradient-dark)" /></g>' +
        '</svg>';

    function renderEolBanner(data, current) {
        var slot = document.getElementById("rdb-banner");
        if (!slot || document.getElementById("rdb-eol-banner")) {
            return;
        }
        var banner = el("div", {
            id: "rdb-eol-banner",
            role: "note",
            class: "mb-10 flex rounded-3xl bg-amber-50 p-6 dark:bg-raven-800/60 dark:ring-1 dark:ring-raven-300/10"
        });
        banner.innerHTML = warningIcon;
        var body = el("div", { class: "ml-4 flex-auto" });
        body.appendChild(el("p", { class: "m-0 text-lg font-semibold text-amber-900 dark:text-amber-500" },
            "This line is no longer supported"));
        var text = el("p", { class: "mt-2 text-amber-800 dark:text-raven-300" });
        var sentence = "This guide is for RavenDB " + current.line + ", which RavenDB no longer supports";
        sentence += current.end_of_support ? " (support ended on " + current.end_of_support + "). " : ". ";
        text.appendChild(document.createTextNode(sentence));
        var latest = data.lines.filter(function (line) { return line.line === data.latest; })[0];
        if (latest && latest !== current) {
            text.appendChild(el("a", {
                href: targetFor(latest),
                class: "font-semibold text-amber-900 underline decoration-amber-400 decoration-2 underline-offset-4 dark:text-amber-400 dark:decoration-amber-700"
            }, "Read the " + latest.line + " guide"));
            text.appendChild(document.createTextNode("."));
        }
        body.appendChild(text);
        banner.appendChild(body);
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
        renderDrawerList(data, current);
        if (current.status === "eol") {
            renderEolBanner(data, current);
        }
        var api = document.getElementById("rdb-api-link");
        if (api && current.api) {
            api.href = new URL(current.api, siteRoot).href;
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
