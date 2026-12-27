if (location.protocol === "chrome-extension:" && window === top && globalThis.chrome?.tabs?.query) {
  const { tabs } = chrome
  const query = tabs.query.bind(tabs)
  const beside = async (asked) => {
    if (!asked.active) return query(asked)
    const { currentWindow, lastFocusedWindow, windowId, ...rest } = asked
    const [found, own] = await Promise.all([query(rest), tabs.getCurrent()])
    const score = ({ url, lastAccessed }) => (url === window.latticePage ? Infinity : (lastAccessed ?? 0))
    return found
      .filter(({ id }) => id !== own?.id)
      .sort((one, next) => (score(next) > score(one)) - (score(next) < score(one)))
      .slice(0, 1)
  }
  tabs.query = (asked, then) => {
    const found = beside(asked)
    return then ? void found.then(then) : found
  }
  window.close = () => window.ipc.postMessage("close")
  if (location.pathname === "/sidepanel.html" && !location.search) {
    beside({ active: true }).then(([page]) => page && location.replace(`?tabId=${page.id}`))
  }
}