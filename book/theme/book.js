// The documentation theme's page script; it replaces mdBook's book.js (see index.hbs).
//
// - code samples: highlight.js, a copy button
// - the light, dark and system theme menu
// - the header's background once the page scrolls
// - the navigation drawer on small screens (a Tailwind Plus <el-dialog>, from elements.js)
// - "On this page", from the page's headings
// - the search dialog around mdBook's searcher.js, and Ctrl+K or Cmd+K to open it
// - Left and Right arrow keys go to the previous and next chapter
"use strict";

/* global hljs */

// searcher.js calls this to decide whether a key press belongs to something else.
// eslint-disable-next-line no-unused-vars
function mdbook_something_else_has_focus(e) {
    const target = e && e.target;
    if (!target || target === document.body) {
        return false;
    }
    const tag = target.tagName;
    return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || target.isContentEditable;
}

(function () {
    const html = document.documentElement;

    function template(id) {
        const node = document.getElementById(id);
        return node ? node.innerHTML : "";
    }

    function anyModifier(e) {
        return e.altKey || e.ctrlKey || e.metaKey || e.shiftKey;
    }

    function searchIsOpen() {
        const wrapper = document.getElementById("mdbook-search-wrapper");
        return !!wrapper && !wrapper.classList.contains("hidden");
    }

    // -----------------------------------------------------------------------------------
    // Code samples

    function initCode() {
        if (typeof hljs !== "undefined") {
            hljs.configure({ ignoreUnescapedHTML: true });
        }
        const copyIcon = template("rdb-icon-copy");
        const checkIcon = template("rdb-icon-check");

        document.querySelectorAll("#mdbook-content pre > code").forEach(function (code) {
            // Lines mdBook hides (doctest setup) are not part of the sample a reader copies.
            code.querySelectorAll(".boring").forEach(function (line) { line.remove(); });

            const languageClass = Array.from(code.classList).find(function (c) {
                return c.indexOf("language-") === 0;
            });
            const language = languageClass ? languageClass.slice("language-".length) : "";
            if (typeof hljs !== "undefined" && language && hljs.getLanguage(language)) {
                hljs.highlightElement(code);
            }

            const pre = code.parentElement;
            const button = document.createElement("button");
            button.type = "button";
            button.className = "rdb-copy";
            button.setAttribute("aria-label", "Copy the code");
            button.innerHTML = copyIcon + "<span>Copy</span>";
            button.addEventListener("click", function () {
                copyText(code.textContent.replace(/\n$/, "")).then(function () {
                    button.innerHTML = checkIcon + "<span>Copied</span>";
                    button.setAttribute("data-copied", "");
                    window.setTimeout(function () {
                        button.innerHTML = copyIcon + "<span>Copy</span>";
                        button.removeAttribute("data-copied");
                    }, 1600);
                }, function () {
                    button.querySelector("span").textContent = "Press Ctrl+C";
                    selectContents(code);
                });
            });
            pre.appendChild(button);
        });
    }

    function copyText(text) {
        if (navigator.clipboard && window.isSecureContext) {
            return navigator.clipboard.writeText(text);
        }
        return new Promise(function (resolve, reject) {
            const area = document.createElement("textarea");
            area.value = text;
            area.setAttribute("readonly", "");
            area.style.position = "fixed";
            area.style.opacity = "0";
            document.body.appendChild(area);
            area.select();
            let ok = false;
            try { ok = document.execCommand("copy"); } catch (e) { ok = false; }
            area.remove();
            (ok ? resolve : reject)();
        });
    }

    function selectContents(node) {
        const range = document.createRange();
        range.selectNodeContents(node);
        const selection = window.getSelection();
        selection.removeAllRanges();
        selection.addRange(range);
    }

    // -----------------------------------------------------------------------------------
    // Light, dark or the system's choice. The page's head applies the stored choice before
    // the first paint; this keeps it in step with the menu and the system setting.

    function initTheme() {
        const system = window.matchMedia("(prefers-color-scheme: dark)");
        const options = Array.from(document.querySelectorAll("[data-theme-choice]"));
        function apply(choice) {
            html.dataset.theme = choice;
            html.classList.toggle("dark", choice === "dark" || (choice === "system" && system.matches));
            options.forEach(function (option) {
                if (option.dataset.themeChoice === choice) {
                    option.setAttribute("data-selected", "");
                    option.setAttribute("aria-checked", "true");
                } else {
                    option.removeAttribute("data-selected");
                    option.setAttribute("aria-checked", "false");
                }
            });
        }
        options.forEach(function (option) {
            option.setAttribute("role", "menuitemradio");
            option.addEventListener("click", function () {
                const choice = option.dataset.themeChoice;
                try {
                    if (choice === "system") {
                        localStorage.removeItem("rdb-theme");
                    } else {
                        localStorage.setItem("rdb-theme", choice);
                    }
                } catch (e) { /* storage disabled */ }
                apply(choice);
            });
        });
        system.addEventListener("change", function () {
            if (html.dataset.theme === "system") {
                apply("system");
            }
        });
        apply(html.dataset.theme || "system");
    }

    // -----------------------------------------------------------------------------------
    // The header: transparent over the page's top in dark mode, solid once it scrolls.

    function initHeader() {
        const header = document.getElementById("rdb-header");
        if (!header) {
            return;
        }
        function update() {
            header.dataset.scrolled = String(window.scrollY > 0);
        }
        window.addEventListener("scroll", update, { passive: true });
        update();
    }

    // -----------------------------------------------------------------------------------
    // Navigation: the drawer below the lg breakpoint, the sidebar's scroll position above it.

    function initNav() {
        const drawer = document.getElementById("rdb-mobile-nav");
        const wide = window.matchMedia("(min-width: 64rem)");
        if (drawer) {
            const element = drawer.closest("el-dialog");
            // Show the current chapter when the drawer opens.
            drawer.addEventListener("toggle", function () {
                if (!drawer.open) {
                    return;
                }
                const active = drawer.querySelector("a.active");
                if (active) {
                    active.scrollIntoView({ block: "center" });
                }
            });
            wide.addEventListener("change", function (e) {
                if (e.matches && drawer.open) {
                    if (element && typeof element.hide === "function") {
                        element.hide({ restoreFocus: false });
                    } else {
                        drawer.close();
                    }
                }
            });
        }
        // Desktop: the sidebar keeps its scroll position from page to page when a reader
        // follows its links, and otherwise scrolls the current chapter into view, without
        // moving the page.
        const sidebar = document.getElementById("rdb-sidebar");
        if (!sidebar) {
            return;
        }
        const key = "rdb-sidebar-scroll";
        sidebar.addEventListener("click", function (e) {
            if (e.target.closest("a[href]")) {
                try { sessionStorage.setItem(key, String(sidebar.scrollTop)); } catch (err) { /* storage disabled */ }
            }
        });
        let kept = null;
        try {
            kept = sessionStorage.getItem(key);
            sessionStorage.removeItem(key);
        } catch (err) { /* storage disabled */ }
        if (kept !== null) {
            sidebar.scrollTop = parseFloat(kept) || 0;
        }
        const active = sidebar.querySelector("a.active");
        if (active && wide.matches) {
            const box = sidebar.getBoundingClientRect();
            const rect = active.getBoundingClientRect();
            if (rect.bottom > box.bottom || rect.top < box.top) {
                sidebar.scrollTop += rect.top - box.top - box.height / 3;
            }
        }
    }

    // -----------------------------------------------------------------------------------
    // On this page: the page's h2 headings, each with its h3 headings beneath it.

    function initToc() {
        const panel = document.getElementById("rdb-toc-panel");
        const toc = document.getElementById("rdb-toc");
        const article = document.querySelector("#mdbook-content article");
        if (!panel || !toc || !article) {
            return;
        }
        const headings = Array.from(article.querySelectorAll("h2[id], h3[id]"));
        if (headings.length < 2) {
            return;
        }
        const linkClass = "text-raven-500 hover:text-raven-700 data-active:text-petrol-600 dark:text-raven-400 dark:hover:text-raven-300 dark:data-active:text-petrol-300";
        const entries = [];
        let section = null;
        headings.forEach(function (heading) {
            const link = document.createElement("a");
            link.href = "#" + heading.id;
            link.textContent = heading.textContent.trim();
            link.className = linkClass;
            const item = document.createElement("li");
            item.appendChild(link);
            if (heading.tagName === "H3" && section) {
                if (!section.list) {
                    section.list = document.createElement("ol");
                    section.list.setAttribute("role", "list");
                    section.list.className = "mt-2 space-y-3 pl-5";
                    section.item.appendChild(section.list);
                }
                section.list.appendChild(item);
                entries.push({ heading: heading, link: link, parent: section });
            } else {
                toc.appendChild(item);
                section = { item: item, link: link, list: null };
                entries.push({ heading: heading, link: link, parent: null, section: section });
            }
        });
        panel.hidden = false;

        let ticking = false;
        function update() {
            ticking = false;
            const threshold = parseFloat(getComputedStyle(html).scrollPaddingTop) || 100;
            let current = 0;
            entries.forEach(function (entry, index) {
                if (entry.heading.getBoundingClientRect().top - threshold <= 1) {
                    current = index;
                }
            });
            // At the very bottom, the last heading is current even if it can't reach the top.
            if (window.innerHeight + window.scrollY >= document.documentElement.scrollHeight - 2) {
                current = entries.length - 1;
            }
            const active = entries[current];
            entries.forEach(function (entry) {
                const on = entry === active || (active.parent && entry.section === active.parent);
                entry.link.toggleAttribute("data-active", on);
                if (entry === active) {
                    entry.link.setAttribute("aria-current", "location");
                } else {
                    entry.link.removeAttribute("aria-current");
                }
            });
        }
        window.addEventListener("scroll", function () {
            if (!ticking) {
                ticking = true;
                window.requestAnimationFrame(update);
            }
        }, { passive: true });
        update();
    }

    // -----------------------------------------------------------------------------------
    // Search: searcher.js shows and hides #mdbook-search-wrapper; this makes it a dialog.

    function initSearch() {
        const wrapper = document.getElementById("mdbook-search-wrapper");
        const toggle = document.getElementById("mdbook-search-toggle");
        const input = document.getElementById("mdbook-searchbar");
        if (!wrapper || !toggle || !input) {
            return;
        }
        // searcher.js scrolls the page to the top when it opens the search bar, and when it
        // closes it or moves into the results it focuses a scratch element in the sticky
        // header, which in Chrome scrolls to the top as well. A dialog needs none of that:
        // the page stays where it was while the dialog is open and after it closes.
        let pinned = null;
        function pin() {
            if (pinned === null && !searchIsOpen()) {
                pinned = window.scrollY;
            }
        }
        toggle.addEventListener("click", pin, true);
        window.addEventListener("keydown", function (e) {
            if ((e.key === "/" || e.key === "s") && !anyModifier(e) && !mdbook_something_else_has_focus(e)) {
                pin();
            }
        }, true);
        window.addEventListener("scroll", function () {
            if (pinned !== null && searchIsOpen() && Math.abs(window.scrollY - pinned) > 1) {
                window.scrollTo(0, pinned);
            }
        }, { passive: true });

        // The observer runs after the searcher.js handler that opened or closed the dialog,
        // so after its scrolling.
        let returnFocus = null;
        new MutationObserver(function () {
            const open = searchIsOpen();
            html.classList.toggle("overflow-hidden", open);
            if (pinned === null && open) {
                pinned = window.scrollY;
            }
            if (pinned !== null) {
                window.scrollTo(0, pinned);
            }
            if (open) {
                returnFocus = returnFocus || document.activeElement;
                window.requestAnimationFrame(function () { input.focus(); });
            } else {
                pinned = null;
                if (returnFocus) {
                    if (document.activeElement === document.body || wrapper.contains(document.activeElement)) {
                        returnFocus.focus({ preventScroll: true });
                    }
                    returnFocus = null;
                }
            }
        }).observe(wrapper, { attributes: true, attributeFilter: ["class"] });

        // searcher.js closes the dialog on Escape; this closes it on a click outside it too.
        const scroller = document.getElementById("rdb-search-scroller");
        if (scroller) {
            scroller.addEventListener("click", function (e) {
                if (e.target === scroller && searchIsOpen()) {
                    toggle.click();
                }
            });
        }

        // Ctrl+K, or Cmd+K on Apple systems, as well as searcher.js's own "/" and "S".
        const apple = /(Mac|iPhone|iPod|iPad)/i.test(navigator.platform);
        document.querySelectorAll("[data-rdb-modifier]").forEach(function (node) {
            node.textContent = apple ? "⌘" : "Ctrl\u00a0";
        });
        window.addEventListener("keydown", function (e) {
            if (e.key.toLowerCase() === "k" && (apple ? e.metaKey : e.ctrlKey) && !e.altKey && !e.shiftKey) {
                e.preventDefault();
                if (searchIsOpen()) {
                    input.focus();
                    input.select();
                } else {
                    toggle.click();
                }
            }
        });
    }

    // -----------------------------------------------------------------------------------
    // Chapter navigation with the arrow keys

    function initKeys() {
        document.addEventListener("keydown", function (e) {
            if (anyModifier(e) || e.defaultPrevented || searchIsOpen() || mdbook_something_else_has_focus(e)) {
                return;
            }
            const rtl = html.dir === "rtl";
            let rel = null;
            if (e.key === "ArrowLeft") {
                rel = rtl ? "next" : "prev";
            } else if (e.key === "ArrowRight") {
                rel = rtl ? "prev" : "next";
            }
            if (!rel) {
                return;
            }
            const link = document.querySelector("a[rel~='" + rel + "']");
            if (link) {
                e.preventDefault();
                window.location.href = link.href;
            }
        });
    }

    initTheme();
    initHeader();
    initCode();
    initNav();
    initToc();
    initSearch();
    initKeys();
})();
