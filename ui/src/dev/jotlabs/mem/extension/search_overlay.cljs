(ns dev.jotlabs.mem.extension.search-overlay)

(declare destroy!)

(def container-id "mem-search-overlay-root")

;; --- State ---

(def state (atom {:query ""
                  :results []
                  :loading false
                  :selected 0}))

;; --- API ---

(defn fetch-results! [query]
  (js/console.log "[mem] fetch-results! query:" query)
  (if (< (count query) 2)
    (swap! state assoc :results [] :loading false)
    (do
      (swap! state assoc :loading true)
      (.. js/chrome -runtime
          (sendMessage #js {:type "mem-search" :query query}
            (fn [json]
              (if (and json (not (.-error json)))
                (do
                  (js/console.log "[mem] search response:" json)
                  (swap! state assoc
                         :results (js->clj (.-results json) :keywordize-keys true)
                         :loading false
                         :selected 0))
                (do
                  (js/console.error "[mem] search failed:" (when json (.-error json)))
                  (swap! state assoc :results [] :loading false)))))))))

;; --- Debounce ---

(def debounce-id (atom nil))

(defn debounced-search! [query]
  (js/console.log "[mem] debounced-search! query:" query)
  (when @debounce-id (js/clearTimeout @debounce-id))
  (reset! debounce-id (js/setTimeout #(fetch-results! query) 180)))

;; --- Time helpers ---

(defn relative-time [iso]
  (when iso
    (let [ms (- (.getTime (js/Date.)) (.getTime (js/Date. iso)))
          m (Math/floor (/ ms 60000))
          h (Math/floor (/ m 60))
          d (Math/floor (/ h 24))]
      (cond (< m 1)  "just now"
            (< m 60) (str m "m ago")
            (< h 24) (str h "h ago")
            (< d 30) (str d "d ago")
            :else    (subs iso 0 10)))))

(defn short-url [url]
  (try
    (let [u (js/URL. url)
          s (str (.-hostname u) (.-pathname u))]
      (if (> (count s) 60) (str (subs s 0 60) "...") s))
    (catch :default _ url)))

;; --- DOM rendering (no React — keeps the content script tiny) ---

(def styles
  "* { margin:0; padding:0; box-sizing:border-box; font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',system-ui,sans-serif; }
   .mem-backdrop { position:fixed; inset:0; background:rgba(0,0,0,0.55); z-index:2147483646; }
   .mem-panel { position:fixed; top:10vh; left:50%; transform:translateX(-50%); width:min(640px,90vw); max-height:75vh; background:#0f0f1e; border:1px solid #2a2a40; border-radius:14px; box-shadow:0 16px 64px rgba(0,0,0,0.6); z-index:2147483647; display:flex; flex-direction:column; overflow:hidden; animation:mem-fade .12s ease-out; }
   @keyframes mem-fade { from{opacity:0;transform:translateX(-50%) translateY(-12px)} to{opacity:1;transform:translateX(-50%) translateY(0)} }
   .mem-bar { padding:16px 20px; border-bottom:1px solid #1e1e30; }
   .mem-input { width:100%; background:#0a0a14; border:1px solid #333; border-radius:8px; padding:12px 16px; font-size:16px; color:#e0e0e8; outline:none; }
   .mem-input:focus { border-color:#7c3aed; }
   .mem-input::placeholder { color:#555; }
   .mem-results { overflow-y:auto; padding:4px 0; flex:1; }
   .mem-item { padding:10px 20px; cursor:pointer; border-left:3px solid transparent; }
   .mem-item:hover { background:#16162a; }
   .mem-item.active { background:#1a1a32; border-left-color:#7c3aed; }
   .mem-title { font-size:14px; font-weight:500; color:#e0e0e8; margin-bottom:2px; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
   .mem-url { font-size:11px; color:#555; font-family:'SF Mono',monospace; margin-bottom:4px; overflow:hidden; text-overflow:ellipsis; white-space:nowrap; }
   .mem-snippet { font-size:13px; color:#888; line-height:1.4; display:-webkit-box; -webkit-line-clamp:2; -webkit-box-orient:vertical; overflow:hidden; }
   .mem-snippet b { color:#ccc; font-weight:500; }
   .mem-note { font-size:12px; color:#7c3aed; font-style:italic; margin-bottom:2px; }
   .mem-meta { font-size:11px; color:#444; margin-top:4px; display:flex; gap:10px; }
   .mem-empty { padding:24px 20px; color:#555; font-size:14px; text-align:center; }
   .mem-hint { font-size:11px; color:#444; padding:8px 20px; border-top:1px solid #1e1e30; text-align:center; }
   .mem-hint kbd { background:#1a1a2e; border:1px solid #333; border-radius:3px; padding:0 4px; font-family:'SF Mono',monospace; font-size:10px; }")

(defn render! []
  (let [{:keys [query results loading selected]} @state
        shadow (some-> (js/document.getElementById container-id) .-shadowRoot)]
    (when shadow
      (let [panel (.querySelector shadow ".mem-panel")
            results-el (.querySelector shadow ".mem-results")]
        (when results-el
          (set! (.-innerHTML results-el)
                (cond
                  loading
                  "<div class='mem-empty'>searching...</div>"

                  (and (>= (count query) 2) (empty? results))
                  "<div class='mem-empty'>no results</div>"

                  (< (count query) 2)
                  "<div class='mem-empty'>type to search your memory</div>"

                  :else
                  (apply str
                    (map-indexed
                     (fn [i {:keys [title url snippets note created_at score]}]
                       (str "<div class='mem-item" (when (= i selected) " active") "' data-idx='" i "'>"
                            "<div class='mem-title'>" (or title "") "</div>"
                            "<div class='mem-url'>" (short-url (or url "")) "</div>"
                            (when (seq note) (str "<div class='mem-note'>\"" note "\"</div>"))
                            (when (seq snippets) (str "<div class='mem-snippet'>" (first snippets) "</div>"))
                            "<div class='mem-meta'><span>" (relative-time created_at) "</span><span>" (.toFixed (or score 0) 2) "</span></div>"
                            "</div>"))
                     results)))))
        ;; Scroll active item into view
        (when-let [active (.querySelector results-el ".mem-item.active")]
          (.scrollIntoView active #js {:block "nearest"}))))))

(defn suppress-for-vimium
  "Capture-phase listener that blocks ALL keyboard events from reaching
   Vimium C (or any other extension) while the mem overlay is open.
   Also handles Escape/Arrow/Enter since stopImmediatePropagation prevents
   those events from reaching bubble-phase listeners on the input.
   Uses requestAnimationFrame to read input value for regular keys since
   the input event may not fire after stopImmediatePropagation."
  [e]
  (when (js/document.getElementById container-id)
    (.stopImmediatePropagation e)
    (when (= (.-type e) "keydown")
      (let [k (.-key e)]
        (cond
          (= k "Escape")
          (destroy!)

          (= k "ArrowDown")
          (do (.preventDefault e)
              (let [max-idx (max 0 (dec (count (:results @state))))]
                (swap! state update :selected #(min (inc %) max-idx))
                (render!)))

          (= k "ArrowUp")
          (do (.preventDefault e)
              (swap! state update :selected #(max (dec %) 0))
              (render!))

          (= k "Enter")
          (when-let [result (nth (:results @state) (:selected @state) nil)]
            (js/window.open (:url result) "_blank")
            (destroy!))

          :else
          (do
            (js/console.log "[mem] keydown fallback for key:" k)
            (js/requestAnimationFrame
              (fn []
                (when-let [shadow (some-> (js/document.getElementById container-id) .-shadowRoot)]
                  (when-let [input (.querySelector shadow ".mem-input")]
                    (let [v (.-value input)]
                      (js/console.log "[mem] rAF check, input value:" v "state query:" (:query @state))
                      (when (not= v (:query @state))
                        (js/console.log "[mem] rAF triggering search for:" v)
                        (swap! state assoc :query v)
                        (debounced-search! v)))))))))))))

(defn destroy! []
  (.removeEventListener js/document "keydown" suppress-for-vimium true)
  (.removeEventListener js/document "keyup" suppress-for-vimium true)
  (.removeEventListener js/document "keypress" suppress-for-vimium true)
  (remove-watch state ::render)
  (when-let [el (js/document.getElementById container-id)]
    (.removeChild (.-body js/document) el)))

(defn create-overlay! []
  (let [container (js/document.createElement "div")
        shadow (.attachShadow container #js {:mode "open"})
        style-el (js/document.createElement "style")
        html (str "<div class='mem-backdrop'></div>"
                  "<div class='mem-panel'>"
                  "  <div class='mem-bar'><input class='mem-input' type='text' placeholder='search your memory...' autofocus></div>"
                  "  <div class='mem-results'><div class='mem-empty'>type to search your memory</div></div>"
                  "  <div class='mem-hint'><kbd>↑↓</kbd> navigate · <kbd>↵</kbd> open · <kbd>esc</kbd> close</div>"
                  "</div>")]

    (set! (.-id container) container-id)
    (set! (.-textContent style-el) styles)
    (.appendChild shadow style-el)
    (set! (.-innerHTML shadow) (str (.-innerHTML shadow) html))
    (.appendChild (.-body js/document) container)

    ;; Block all key events from reaching Vimium C / page while overlay is open
    (.addEventListener js/document "keydown" suppress-for-vimium true)
    (.addEventListener js/document "keyup" suppress-for-vimium true)
    (.addEventListener js/document "keypress" suppress-for-vimium true)

    (let [input (.querySelector shadow ".mem-input")
          backdrop (.querySelector shadow ".mem-backdrop")
          results-el (.querySelector shadow ".mem-results")]

      ;; Close on backdrop click
      (.addEventListener backdrop "click" (fn [_] (destroy!)))

      ;; Click on result
      (.addEventListener results-el "click"
        (fn [e]
          (let [item (.closest (.-target e) ".mem-item")]
            (when item
              (let [idx (js/parseInt (.getAttribute item "data-idx"))
                    result (nth (:results @state) idx nil)]
                (when result
                  (js/window.open (:url result) "_blank")
                  (destroy!)))))))

      ;; Input text changes (not suppressed — only keydown/keyup/keypress are)
      (.addEventListener input "input"
        (fn [e]
          (let [v (.. e -target -value)]
            (js/console.log "[mem] input event fired, value:" v)
            (swap! state assoc :query v)
            (debounced-search! v))))

      (.focus input))

    ;; Re-render on state changes
    (add-watch state ::render (fn [_ _ _ _] (render!)))))

(defn init []
  (js/console.log "[mem] search overlay init called")
  (if (js/document.getElementById container-id)
    (do (js/console.log "[mem] overlay exists, destroying") (destroy!))
    (do
      (js/console.log "[mem] creating new overlay")
      (reset! state {:query "" :results [] :loading false :selected 0})
      (create-overlay!))))
