/*
Server Sent Events Extension
============================
This extension adds support for Server Sent Events to htmx.  See /www/extensions/sse.md for usage instructions.

*/

(function() {
  /** @type {import("../htmx").HtmxInternalApi} */
  var api

  // Slabs addition: history entries can retain the DOM without an HTMX cleanup.
  // HTMX clears its own data when processing changed attributes. Keep stream
  // and listener ownership across those passes so they cannot leak duplicates.
  const connections = new WeakMap()
  const subscriptions = new WeakMap()
  const owners = '[sse-connect], [data-sse-connect]'
  window.addEventListener('pagehide', function() {
    document.querySelectorAll(owners).forEach(function(elt) {
      const data = connections.get(elt)
      const source = data?.source
      // An explicit sse-close (or application close) is terminal.
      if (!source || (source.readyState === EventSource.CLOSED && !data.retryTimer)) return
      clearTimeout(data.retryTimer)
      data.retryTimer = null
      data.suspended = true
      source.close()
    })
  }, { capture: true })

  window.addEventListener('pageshow', function(event) {
    if (!event.persisted) return
    document.querySelectorAll(owners).forEach(function(elt) {
      const data = connections.get(elt)
      if (!data?.suspended) return
      data.suspended = false
      ensureEventSourceOnElement(elt, 0, true)
    })
  })

  htmx.defineExtension('sse', {

    /**
     * Init saves the provided reference to the internal HTMX API.
     *
     * @param {import("../htmx").HtmxInternalApi} api
     * @returns void
     */
    init: function(apiRef) {
      // store a reference to the internal API.
      api = apiRef

      // set a function in the public API for creating new EventSource objects
      if (htmx.createEventSource == undefined) {
        htmx.createEventSource = createEventSource
      }
    },

    getSelectors: function() {
      return ['[sse-connect]', '[data-sse-connect]', '[sse-swap]', '[data-sse-swap]']
    },

    /**
     * onEvent handles all events passed to this extension.
     *
     * @param {string} name
     * @param {Event} evt
     * @returns void
     */
    onEvent: function(name, evt) {
      var parent = evt.target || evt.detail.elt
      switch (name) {
        case 'htmx:beforeCleanupElement':
          if (connections.get(parent)?.suspended) return
          unsubscribe(parent)
          disconnect(parent, 'nodeReplaced')
          return

        // Try to create EventSources when elements are processed
        case 'htmx:afterProcessNode':
          ensureEventSourceOnElement(parent)
      }
    }
  })

  /// ////////////////////////////////////////////
  // HELPER FUNCTIONS
  /// ////////////////////////////////////////////

  /**
   * createEventSource is the default method for creating new EventSource objects.
   * it is hoisted into htmx.config.createEventSource to be overridden by the user, if needed.
   *
   * @param {string} url
   * @returns EventSource
   */
  function createEventSource(url) {
    return new EventSource(url, { withCredentials: true })
  }

  function disconnect(elt, type) {
    const data = connections.get(elt)
    if (!data) return
    connections.delete(elt)
    clearTimeout(data.retryTimer)
    const source = data.source
    if (source.readyState !== EventSource.CLOSED) {
      source.close()
      api.triggerEvent(elt, 'htmx:sseClose', { source, type })
    }
  }

  function unsubscribe(elt) {
    subscriptions.get(elt)?.controller.abort()
    subscriptions.delete(elt)
  }

  /**
   * registerSSE looks for attributes that can contain sse events, right
   * now hx-trigger and sse-swap and adds listeners based on these attributes too
   * the closest event source
   *
   * @param {HTMLElement} elt
   */
  function registerSSE(elt) {
    unsubscribe(elt)
    const sseSwapAttr = api.getAttributeValue(elt, 'sse-swap')
    const trigger = api.getAttributeValue(elt, 'hx-trigger')
    if (!sseSwapAttr && !trigger?.includes('sse:')) return

    const sourceElement = api.getClosestMatch(elt, hasEventSource)
    if (!sourceElement) return
    const source = connections.get(sourceElement).source
    const controller = new AbortController()
    subscriptions.set(elt, { source, controller })

    if (sseSwapAttr) {
      var sseEventNames = sseSwapAttr.split(',')

      for (var i = 0; i < sseEventNames.length; i++) {
        const sseEventName = sseEventNames[i].trim()
        const listener = function(event) {
          // If the source is missing then close SSE
          if (maybeCloseSSESource(sourceElement)) {
            return
          }

          // If the body no longer contains the element, remove the listener
          if (!api.bodyContains(elt)) {
            source.removeEventListener(sseEventName, listener)
            return
          }

          // swap the response into the DOM and trigger a notification
          if (!api.triggerEvent(elt, 'htmx:sseBeforeMessage', event)) {
            return
          }
          swap(elt, event.data)
          api.triggerEvent(elt, 'htmx:sseMessage', event)
        }

        // Register the new listener
        source.addEventListener(sseEventName, listener, { signal: controller.signal })
      }
    }

    // Add message handlers for every `hx-trigger="sse:*"` attribute
    if (trigger) {
      var triggerSpecs = api.getTriggerSpecs(elt)
      triggerSpecs.forEach(function(ts) {
        if (ts.trigger.slice(0, 4) !== 'sse:') {
          return
        }

        var listener = function (event) {
          if (maybeCloseSSESource(sourceElement)) {
            return
          }
          if (!api.bodyContains(elt)) {
            source.removeEventListener(ts.trigger.slice(4), listener)
            return
          }
          // Trigger events to be handled by the rest of htmx
          htmx.trigger(elt, ts.trigger, event)
          htmx.trigger(elt, 'htmx:sseMessage', event)
        }

        // Register the new listener
        source.addEventListener(ts.trigger.slice(4), listener, { signal: controller.signal })
      })
    }
  }

  function ensureEventSourceOnElement(elt, retryCount, restoring) {
    const url = api.getAttributeValue(elt, 'sse-connect')
    const data = connections.get(elt)
    if (data?.suspended) return
    if (data && data.url !== url) disconnect(elt, 'nodeReplaced')
    if (url && (data?.url !== url || retryCount || restoring)) {
      ensureEventSource(elt, url, retryCount, data?.source, restoring || data?.restoring)
    }

    registerSSE(elt)
  }

  function ensureEventSource(elt, url, retryCount, previous, restoring) {
    const source = htmx.createEventSource(url)
    const data = { source, url, restoring }
    connections.set(elt, data)

    // Rebind only listeners that belonged to this source, never a nested stream.
    // Do it before open so the first message cannot race listener registration.
    if (previous) {
      elt.querySelectorAll('[sse-swap], [data-sse-swap], [hx-trigger], [data-hx-trigger]').forEach(function(child) {
        if (subscriptions.get(child)?.source === previous) registerSSE(child)
      })
    }

    source.onerror = function(err) {
      if (data.suspended || connections.get(elt) !== data) return
      // Log an error event
      api.triggerErrorEvent(elt, 'htmx:sseError', { error: err, source })

      // If parent no longer exists in the document, then clean up this EventSource
      if (maybeCloseSSESource(elt)) {
        return
      }

      // Otherwise, try to reconnect the EventSource
      if (source.readyState === EventSource.CLOSED) {
        retryCount = retryCount || 0
        retryCount = Math.max(Math.min(retryCount * 2, 128), 1)
        var timeout = retryCount * 500
        clearTimeout(data.retryTimer)
        data.retryTimer = window.setTimeout(function() {
          data.retryTimer = null
          if (connections.get(elt) === data && api.bodyContains(elt)) {
            ensureEventSourceOnElement(elt, retryCount)
          }
        }, timeout)
      }
    }

    source.onopen = function() {
      if (data.suspended || connections.get(elt) !== data) return
      retryCount = 0
      api.triggerEvent(elt, 'htmx:sseOpen', { source })
      if (data.restoring) {
        data.restoring = false
        api.triggerEvent(elt, 'slabs:sse-restored', { source })
      }
    }

    var closeAttribute = api.getAttributeValue(elt, "sse-close");
    if (closeAttribute) {
      // close eventsource when this message is received
      source.addEventListener(closeAttribute, function() {
        api.triggerEvent(elt, 'htmx:sseClose', {
          source,
          type: 'message',
        })
        source.close()
      });
    }
  }

  /**
   * maybeCloseSSESource confirms that the parent element still exists.
   * If not, then any associated SSE source is closed and the function returns true.
   *
   * @param {HTMLElement} elt
   * @returns boolean
   */
  function maybeCloseSSESource(elt) {
    if (api.bodyContains(elt)) return false
    disconnect(elt, 'nodeMissing')
    return true
  }


  /**
   * @param {HTMLElement} elt
   * @param {string} content
   */
  function swap(elt, content) {
    api.withExtensions(elt, function(extension) {
      content = extension.transformResponse(content, null, elt)
    })

    var swapSpec = api.getSwapSpecification(elt)
    var target = api.getTarget(elt)
    api.swap(target, content, swapSpec)
  }


  function hasEventSource(node) {
    return connections.has(node)
  }
})()
