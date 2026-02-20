(ns dev.jotlabs.mem.extension.capture
  (:require ["@mozilla/readability" :refer [Readability]]))

(defn extract-content
  "Extract main content from the current page using Readability."
  []
  (let [clone (.cloneNode js/document true)
        reader (Readability. clone)
        article (.parse reader)]
    (when article
      {:title (or (.-title article) (.-title js/document))
       :content (.-textContent article)
       :excerpt (.-excerpt article)})))

(defn create-overlay!
  "Inject a minimal 'why are you saving this?' overlay into the page.
   Returns a promise that resolves with the user's note (string or nil).
   Rejects with :cancelled if the user presses Escape or the overlay times out."
  []
  (js/Promise.
   (fn [resolve reject]
     (let [container (js/document.createElement "div")
           shadow (.attachShadow container #js {:mode "closed"})
           style-el (js/document.createElement "style")
           wrapper (js/document.createElement "div")
           input (js/document.createElement "input")
           hint (js/document.createElement "div")
           ;; Mutable ref so cleanup and on-doc-keydown can reference each other
           listeners (atom {})
           cleanup (fn []
                     (let [{:keys [on-keydown on-suppress]} @listeners]
                       (when on-keydown
                         (.removeEventListener js/document "keydown" on-keydown true))
                       (when on-suppress
                         (.removeEventListener js/document "keyup" on-suppress true)
                         (.removeEventListener js/document "keypress" on-suppress true)))
                     (when (.contains js/document.body container)
                       (.removeChild js/document.body container)))
           done? (atom false)
           finish! (fn [v]
                     (when-not @done?
                       (reset! done? true)
                       (cleanup)
                       (resolve v)))
           cancel! (fn []
                     (when-not @done?
                       (reset! done? true)
                       (cleanup)
                       (reject :cancelled)))
           suppress (fn [e]
                      (when (.contains js/document.body container)
                        (.stopImmediatePropagation e)))
           on-doc-keydown (fn [e]
                            (when (.contains js/document.body container)
                              (.stopImmediatePropagation e)
                              (cond
                                (= (.-key e) "Enter")
                                (let [v (.-value input)]
                                  (finish! (when (seq v) v)))

                                (= (.-key e) "Escape")
                                (cancel!))))]

       (reset! listeners {:on-keydown on-doc-keydown :on-suppress suppress})

       (set! (.-textContent style-el)
             "* { margin: 0; padding: 0; box-sizing: border-box; font-family: -apple-system, BlinkMacSystemFont, 'Segoe UI', system-ui, sans-serif; }
              .mem-overlay { position: fixed; top: 16px; right: 16px; z-index: 2147483647; background: #1a1a2e; border: 1px solid #333; border-radius: 10px; padding: 12px 16px; box-shadow: 0 8px 32px rgba(0,0,0,0.4); min-width: 320px; animation: mem-slide-in 0.15s ease-out; }
              @keyframes mem-slide-in { from { opacity: 0; transform: translateY(-8px); } to { opacity: 1; transform: translateY(0); } }
              .mem-input { width: 100%; background: #0d0d1a; border: 1px solid #444; border-radius: 6px; padding: 8px 12px; color: #e0e0e0; font-size: 14px; outline: none; }
              .mem-input:focus { border-color: #7c3aed; }
              .mem-input::placeholder { color: #666; }
              .mem-hint { color: #555; font-size: 11px; margin-top: 6px; text-align: right; }")

       (set! (.-className wrapper) "mem-overlay")
       (set! (.-type input) "text")
       (set! (.-className input) "mem-input")
       (set! (.-placeholder input) "Why are you saving this? (Esc to skip)")
       (set! (.-className hint) "mem-hint")
       (set! (.-textContent hint) "Enter ↵ to save · Esc to skip")

       ;; Capture-phase listeners block Vimium C and handle Escape-when-unfocused
       (.addEventListener js/document "keydown" on-doc-keydown true)
       (.addEventListener js/document "keyup" suppress true)
       (.addEventListener js/document "keypress" suppress true)

       ;; Auto-dismiss after 8 seconds (cancels, does not save)
       (js/setTimeout cancel! 8000)

       (.appendChild wrapper input)
       (.appendChild wrapper hint)
       (.appendChild shadow style-el)
       (.appendChild shadow wrapper)
       (.appendChild js/document.body container)
       (.focus input)))))

(defn send-to-background!
  "Send extracted content to the background service worker."
  [data]
  (when (and js/chrome (.-runtime js/chrome))
    (.. js/chrome -runtime
        (sendMessage #js {:type "mem-capture"
                          :data (clj->js data)}))))

(defn run-capture!
  "Full capture flow: extract content, show overlay, send to background.
   If the user presses Escape or the overlay times out, nothing is saved."
  []
  (let [extracted (extract-content)
        url (.-href js/window.location)]
    (if extracted
      (-> (create-overlay!)
          (.then (fn [note]
                   (send-to-background!
                    {:url url
                     :title (:title extracted)
                     :content (:content extracted)
                     :note note})))
          (.catch (fn [_] (js/console.log "[mem] capture cancelled"))))
      ;; Fallback: capture basic metadata without Readability extraction
      (-> (create-overlay!)
          (.then (fn [note]
                   (send-to-background!
                    {:url url
                     :title (.-title js/document)
                     :content (.-textContent (or (.querySelector js/document "main")
                                                 (.querySelector js/document "article")
                                                 (.-body js/document)))
                     :note note})))
          (.catch (fn [_] (js/console.log "[mem] capture cancelled")))))))

(defn init []
  (js/console.log "[mem] content script injected")
  (run-capture!))
