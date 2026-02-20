(ns dev.jotlabs.mem.web.app
  (:require [reagent.core :as r]
            [reagent.dom.client :as rdc]))

;; --- State ---

(defonce app-state
  (r/atom {:query ""
           :results []
           :loading false
           :selected-idx 0
           :expanded-id nil
           :total nil}))

;; --- API ---

(def api-base "")

(defn search! [query]
  (if (< (count query) 2)
    (swap! app-state assoc :results [] :loading false :total nil)
    (do
      (swap! app-state assoc :loading true)
      (-> (js/fetch (str api-base "/api/search?q=" (js/encodeURIComponent query) "&limit=20"))
          (.then (fn [resp] (.json resp)))
          (.then (fn [json]
                   (let [results (js->clj (.-results json) :keywordize-keys true)]
                     (swap! app-state assoc
                            :results results
                            :loading false
                            :selected-idx 0
                            :expanded-id nil))))
          (.catch (fn [_]
                    (swap! app-state assoc :results [] :loading false)))))))

;; --- Debounce ---

(defonce debounce-timer (atom nil))

(defn debounced-search! [query]
  (when @debounce-timer
    (js/clearTimeout @debounce-timer))
  (reset! debounce-timer
          (js/setTimeout #(search! query) 200)))

;; --- Time formatting ---

(defn relative-time [iso-str]
  (when iso-str
    (let [then (.getTime (js/Date. iso-str))
          now (.getTime (js/Date.))
          diff-ms (- now then)
          minutes (Math/floor (/ diff-ms 60000))
          hours (Math/floor (/ minutes 60))
          days (Math/floor (/ hours 24))]
      (cond
        (< minutes 1) "just now"
        (< minutes 60) (str minutes "m ago")
        (< hours 24) (str hours "h ago")
        (< days 30) (str days "d ago")
        :else (let [d (js/Date. iso-str)]
                (str (.getFullYear d) "-"
                     (.padStart (str (inc (.getMonth d))) 2 "0") "-"
                     (.padStart (str (.getDate d)) 2 "0")))))))

(defn truncate-url [url max-len]
  (try
    (let [u (js/URL. url)
          display (str (.-hostname u) (.-pathname u))]
      (if (> (count display) max-len)
        (str (subs display 0 max-len) "...")
        display))
    (catch :default _ url)))

;; --- Components ---

(defn result-card [{:keys [id url title snippets note created_at score]} idx]
  (let [{:keys [selected-idx expanded-id]} @app-state
        selected? (= idx selected-idx)
        expanded? (= id expanded-id)]
    [:div.result-card {:class (when selected? "selected")
                       :on-click (fn []
                                   (swap! app-state assoc :selected-idx idx))}
     [:div.result-title
      [:a {:href url :target "_blank" :rel "noopener"} title]]
     [:div.result-url (truncate-url url 80)]
     (when (seq note)
       [:div.result-note (str "\"" note "\"")])
     (for [[i snip] (map-indexed vector snippets)]
       ^{:key i}
       [:div.result-snippet {:dangerouslySetInnerHTML {:__html snip}}])
     [:div.result-meta
      [:span (relative-time created_at)]
      [:span.result-score (str (.toFixed score 2))]]
     (when expanded?
       [:div.expanded-content "Loading..."])]))

(defn results-list []
  (let [{:keys [results loading]} @app-state]
    [:div.results
     (cond
       loading
       [:div.status-line "searching..."]

       (empty? results)
       nil

       :else
       (doall
        (for [[idx result] (map-indexed vector results)]
          ^{:key (:id result)}
          [result-card result idx])))]))

(defn search-bar []
  (let [{:keys [query results]} @app-state
        has-results? (seq results)]
    [:div.search-container {:class (when has-results? "has-results")}
     [:div.brand "mem"]
     [:input.search-bar
      {:type "text"
       :placeholder "search your memory..."
       :auto-focus true
       :value query
       :on-change (fn [e]
                    (let [v (.. e -target -value)]
                      (swap! app-state assoc :query v)
                      (debounced-search! v)))
       :on-key-down (fn [e]
                      (let [k (.-key e)
                            {:keys [selected-idx results]} @app-state
                            max-idx (dec (count results))]
                        (cond
                          (= k "ArrowDown")
                          (do (.preventDefault e)
                              (swap! app-state update :selected-idx
                                     #(min (inc %) max-idx)))

                          (= k "ArrowUp")
                          (do (.preventDefault e)
                              (swap! app-state update :selected-idx
                                     #(max (dec %) 0)))

                          (= k "Enter")
                          (when-let [result (get (vec results) selected-idx)]
                            (if (.-metaKey e)
                              (swap! app-state update :expanded-id
                                     #(if (= % (:id result)) nil (:id result)))
                              (js/window.open (:url result) "_blank")))

                          (= k "Escape")
                          (do (swap! app-state assoc :query "" :results [] :expanded-id nil)
                              (.. e -target (focus))))))}]
     (when (and (empty? results) (< (count query) 2))
       [:div.empty-state
        "Type to search your captured tabs."
        [:br]
        [:span.shortcut-hint "↑↓"] " navigate  "
        [:span.shortcut-hint "↵"] " open  "
        [:span.shortcut-hint "⌘↵"] " expand  "
        [:span.shortcut-hint "esc"] " clear"])]))

(defn app []
  [:<>
   [search-bar]
   [results-list]])

;; --- Init ---

(defonce root (atom nil))

(defn ^:export init []
  (let [el (js/document.getElementById "app")]
    (when el
      (if @root
        (.render @root (r/as-element [app]))
        (let [r (rdc/create-root el)]
          (reset! root r)
          (.render r (r/as-element [app])))))))
