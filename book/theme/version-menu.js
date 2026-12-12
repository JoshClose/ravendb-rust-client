// Line switcher for the multi-line documentation site (PLAN.md §7.2).
//
// Each RavenDB line's guide is built into its own folder (`<site>/<line>/`). This script
// reads the list of lines that `cargo xtask docs site` writes at the site root and adds a
// menu to the menu bar that switches lines, staying on the current page when the other line
// has it. Pages of a line whose status is `eol` get an "unsupported line" banner.
//
// The list is read from `versions.json`. Browsers don't let pages opened from disk
// (`file://`) fetch files, so the same data is also written to `versions.js`, which is
// loaded with a script element there. Without either file (e.g. under `mdbook serve`)
// the page simply has no menu.
(function () {
    "use strict";

    // `path_to_root` is defined by mdBook's page template: the relative path from this page
    // to the root of this line's guide ("" for top-level pages). 404.html sets a <base> to
    // the line's site-url instead, which document.baseURI takes into account.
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

    function lineLabel(line) {
        var label = line.line + (line.kind ? " " + line.kind : "");
        return line.status === "eol" ? label + " (unsupported)" : label;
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

    function renderMenu(data, current) {
        var buttons = document.querySelector("#mdbook-menu-bar .right-buttons");
        if (!buttons || document.getElementById("rdb-version-menu")) {
            return;
        }
        var menu = el("span", { id: "rdb-version-menu", class: "rdb-version-menu" });

        var label = el("label", { for: "rdb-line-select", class: "rdb-visually-hidden" }, "RavenDB line");
        var select = el("select", {
            id: "rdb-line-select",
            title: "Switch to the guide for another RavenDB line",
            autocomplete: "off"
        });
        var currentIndex = String(data.lines.indexOf(current));
        data.lines.forEach(function (line, index) {
            var option = el("option", { value: String(index) }, lineLabel(line));
            option.selected = option.defaultSelected = line === current;
            select.appendChild(option);
        });
        select.addEventListener("change", function () {
            var line = data.lines[Number(select.value)];
            if (line && line !== current) {
                window.location.href = targetFor(line);
            }
        });
        // Coming back with the Back button can restore the page with the other line chosen.
        window.addEventListener("pageshow", function () {
            select.value = currentIndex;
        });
        menu.appendChild(label);
        menu.appendChild(select);

        if (current.version) {
            menu.appendChild(el("span", {
                class: "rdb-release",
                title: "Crate version at the tip of the " + (current.branch || current.line) + " branch"
            }, "v" + current.version));
        }
        if (current.api) {
            menu.appendChild(el("a", {
                class: "rdb-api-link",
                href: new URL(current.api, siteRoot).href,
                title: "API reference (rustdoc) for this line"
            }, "API"));
        }
        buttons.insertBefore(menu, buttons.firstChild);
    }

    function renderEolBanner(data, current) {
        var main = document.querySelector("#mdbook-content main") || document.querySelector("main");
        if (!main || document.getElementById("rdb-eol-banner")) {
            return;
        }
        var banner = el("div", { id: "rdb-eol-banner", class: "rdb-eol-banner", role: "note" });
        var strong = el("strong", {}, "Unsupported line. ");
        banner.appendChild(strong);
        var text = "This guide is for the " + current.line + " line, which RavenDB no longer supports";
        text += current.end_of_support ? " (support ended on " + current.end_of_support + "). " : ". ";
        banner.appendChild(document.createTextNode(text));
        var latest = data.lines.filter(function (line) { return line.line === data.latest; })[0];
        if (latest && latest !== current) {
            banner.appendChild(el("a", { href: targetFor(latest) }, "Switch to the " + latest.line + " guide"));
            banner.appendChild(document.createTextNode("."));
        }
        main.insertBefore(banner, main.firstChild);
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
