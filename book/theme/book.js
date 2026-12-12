// The documentation theme's page script; it replaces mdBook's book.js (see index.hbs).
//
// - code samples: highlight.js, a copy button
// - light and dark mode
// - the table of contents as a drawer on small screens
// - "On this page", from the page's headings
// - the search dialog around mdBook's searcher.js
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
    // Light and dark mode

    function initTheme() {
        const button = document.getElementById("rdb-theme-toggle");
        const system = window.matchMedia("(prefers-color-scheme: dark)");
        function label() {
            if (button) {
                button.setAttribute("aria-label", html.classList.contains("dark") ? "Use light mode" : "Use dark mode");
            }
        }
        label();
        if (button) {
            button.addEventListener("click", function () {
                const dark = !html.classList.contains("dark");
                html.classList.toggle("dark", dark);
                try {
                    // Back to following the system when the choice matches it.
                    if (dark === system.matches) {
                        localStorage.removeItem("rdb-theme");
                    } else {
                        localStorage.setItem("rdb-theme", dark ? "dark" : "light");
                    }
                } catch (e) { /* storage disabled */ }
                label();
            });
        }
        system.addEventListener("change", function (e) {
            let choice = null;
            try { choice = localStorage.getItem("rdb-theme"); } catch (err) { /* storage disabled */ }
            if (!choice) {
                html.classList.toggle("dark", e.matches);
                label();
            }
        });
    }

    // -----------------------------------------------------------------------------------
    // The table of contents drawer (below the lg breakpoint)

    function initNav() {
        const toggle = document.getElementById("rdb-nav-toggle");
        const close = document.getElementById("rdb-nav-close");
        const backdrop = document.getElementById("rdb-nav-backdrop");
        const sidebar = document.getElementById("mdbook-sidebar");
        if (!toggle || !sidebar) {
            return;
        }
        function setOpen(open) {
            html.classList.toggle("rdb-nav-open", open);
            toggle.setAttribute("aria-expanded", String(open));
            if (open) {
                const active = sidebar.querySelector("a.active") || sidebar.querySelector("a");
                if (active) {
                    active.focus({ preventScroll: true });
                    active.scrollIntoView({ block: "center" });
                }
            } else if (sidebar.contains(document.activeElement)) {
                toggle.focus();
            }
        }
        toggle.addEventListener("click", function () { setOpen(!html.classList.contains("rdb-nav-open")); });
        if (close) {
            close.addEventListener("click", function () { setOpen(false); });
        }
        if (backdrop) {
            backdrop.addEventListener("click", function () { setOpen(false); });
        }
        sidebar.addEventListener("click", function (e) {
            if (e.target.closest("a")) {
                setOpen(false);
            }
        });
        document.addEventListener("keydown", function (e) {
            if (e.key === "Escape" && html.classList.contains("rdb-nav-open")) {
                setOpen(false);
            }
        });
        window.matchMedia("(min-width: 64rem)").addEventListener("change", function (e) {
            if (e.matches) {
                setOpen(false);
            }
        });
        // Desktop: keep the current chapter in view in the sidebar.
        const active = sidebar.querySelector("a.active");
        if (active && window.matchMedia("(min-width: 64rem)").matches) {
            const box = sidebar.getBoundingClientRect();
            const rect = active.getBoundingClientRect();
            if (rect.bottom > box.bottom || rect.top < box.top) {
                sidebar.scrollTop += rect.top - box.top - box.height / 3;
            }
        }
    }

    // -----------------------------------------------------------------------------------
    // On this page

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
        const links = headings.map(function (heading) {
            const link = document.createElement("a");
            link.href = "#" + heading.id;
            link.textContent = heading.textContent.trim();
            link.setAttribute("data-depth", heading.tagName.charAt(1));
            toc.appendChild(link);
            return link;
        });
        panel.hidden = false;

        let ticking = false;
        function update() {
            ticking = false;
            const threshold = parseFloat(getComputedStyle(html).scrollPaddingTop) || 100;
            let current = 0;
            headings.forEach(function (heading, index) {
                if (heading.getBoundingClientRect().top - threshold <= 1) {
                    current = index;
                }
            });
            // At the very bottom, the last heading is current even if it can't reach the top.
            if (window.innerHeight + window.scrollY >= document.documentElement.scrollHeight - 2) {
                current = headings.length - 1;
            }
            links.forEach(function (link, index) {
                if (index === current) {
                    link.setAttribute("aria-current", "true");
                } else {
                    link.removeAttribute("aria-current");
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
        // searcher.js scrolls to the top when it opens the search bar; a dialog doesn't need
        // that, so put the page back where it was.
        let savedScroll = null;
        function save() { savedScroll = window.scrollY; }
        function restore() {
            if (savedScroll !== null) {
                window.scrollTo(0, savedScroll);
                savedScroll = null;
            }
        }
        toggle.addEventListener("click", save, true);
        toggle.addEventListener("click", restore);
        window.addEventListener("keydown", function (e) {
            if ((e.key === "/" || e.key === "s") && !anyModifier(e) && !mdbook_something_else_has_focus(e)) {
                save();
            }
        }, true);
        document.addEventListener("keydown", restore);

        let returnFocus = null;
        new MutationObserver(function () {
            const open = searchIsOpen();
            html.classList.toggle("overflow-hidden", open);
            if (open) {
                returnFocus = returnFocus || document.activeElement;
                window.requestAnimationFrame(function () { input.focus(); });
            } else if (returnFocus) {
                if (document.activeElement === document.body || wrapper.contains(document.activeElement)) {
                    returnFocus.focus({ preventScroll: true });
                }
                returnFocus = null;
            }
        }).observe(wrapper, { attributes: true, attributeFilter: ["class"] });

        // searcher.js closes the dialog on Escape; this closes it on a click outside it too.
        const backdrop = document.getElementById("rdb-search-backdrop");
        if (backdrop) {
            backdrop.addEventListener("click", function () {
                if (searchIsOpen()) {
                    toggle.click();
                }
            });
        }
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
    initCode();
    initNav();
    initToc();
    initSearch();
    initKeys();
})();
