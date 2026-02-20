(ns dev.jotlabs.mem.extension.background)

(def api-base "http://127.0.0.1:7745")

(defn post-capture!
  "POST extracted content to the local mem API."
  [data]
  (-> (js/fetch (str api-base "/api/capture")
                #js {:method "POST"
                     :headers #js {"Content-Type" "application/json"}
                     :body (js/JSON.stringify (clj->js data))})
      (.then (fn [resp]
               (if (.-ok resp)
                 (.json resp)
                 (throw (js/Error. (str "API error: " (.-status resp)))))))
      (.then (fn [json]
               (js/console.log "[mem] captured:" json)
               json))
      (.catch (fn [err]
                (js/console.error "[mem] capture failed:" err)))))

(defn set-badge!
  "Briefly show a badge on the extension icon."
  [text color]
  (when (and js/chrome (.-action js/chrome))
    (.. js/chrome -action (setBadgeText #js {:text text}))
    (.. js/chrome -action (setBadgeBackgroundColor #js {:color color}))
    (js/setTimeout #(.. js/chrome -action (setBadgeText #js {:text ""})) 2000)))

(defn handle-capture-result!
  "Handle the extraction result from the content script."
  [{:keys [url title content note]}]
  (if (and url title content)
    (-> (post-capture! {:url url
                        :title title
                        :content_text content
                        :note note})
        (.then (fn [_] (set-badge! "✓" "#22c55e")))
        (.catch (fn [_] (set-badge! "✗" "#ef4444"))))
    (do
      (js/console.warn "[mem] incomplete extraction result")
      (set-badge! "✗" "#ef4444"))))

(defn get-active-tab
  "Get the currently active tab. Returns a Promise."
  []
  (-> (.. js/chrome -tabs (query #js {:active true :currentWindow true}))
      (.then (fn [tabs] (aget tabs 0)))))

(defn inject-script!
  "Inject a script file into the given tab."
  [tab-id file]
  (.. js/chrome -scripting
      (executeScript #js {:target #js {:tabId tab-id}
                          :files  #js [file]})))

(defn on-command
  "Handle keyboard commands."
  [command]
  (-> (get-active-tab)
      (.then
       (fn [tab]
         (when tab
           (case command
             "capture-tab"
             (do
               (js/console.log "[mem] capture-tab command for:" (.-url tab))
               (-> (inject-script! (.-id tab) "js/cs/main.js")
                   (.catch (fn [err]
                             (js/console.error "[mem] injection failed:" err)
                             (set-badge! "✗" "#ef4444")))))

             "search-mem"
             (do
               (js/console.log "[mem] search-mem command")
               (-> (inject-script! (.-id tab) "js/search/main.js")
                   (.catch (fn [err]
                             (js/console.error "[mem] search injection failed:" err)))))

             nil))))
      (.catch (fn [err]
                (js/console.error "[mem] failed to get active tab:" err)))))

(defn handle-search!
  "Proxy a search request from content script through the service worker
   to avoid ad-blocker interference."
  [query send-response]
  (-> (js/fetch (str api-base "/api/search?q=" (js/encodeURIComponent query) "&limit=15"))
      (.then (fn [resp]
               (if (.-ok resp)
                 (.json resp)
                 (throw (js/Error. (str "API error: " (.-status resp)))))))
      (.then (fn [json]
               (send-response json)))
      (.catch (fn [err]
                (js/console.error "[mem] search proxy failed:" err)
                (send-response #js {:error (str err)})))))

(defn on-message
  "Handle messages from injected content scripts."
  [message _sender send-response]
  (let [msg-type (.-type message)]
    (cond
      (= msg-type "mem-capture")
      (do (handle-capture-result! (js->clj (.-data message) :keywordize-keys true))
          (send-response #js {:ok true}))

      (= msg-type "mem-search")
      (handle-search! (.-query message) send-response)))
  true)

(defn init []
  (js/console.log "[mem] background service worker loaded")
  (when (and js/chrome (.-commands js/chrome))
    (.. js/chrome -commands -onCommand (addListener on-command)))
  (when (and js/chrome (.-runtime js/chrome))
    (.. js/chrome -runtime -onMessage (addListener on-message))))
