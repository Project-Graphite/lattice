(asked) => {
  const MOST = 400000
  const ROLES = ['button', 'link', 'checkbox', 'radio', 'switch', 'tab', 'menuitem', 'menuitemcheckbox', 'menuitemradio', 'option', 'combobox', 'textbox', 'searchbox', 'slider', 'spinbutton', 'treeitem']
  const USED = ['a[href]', 'button', 'input:not([type=hidden])', 'select', 'textarea', 'summary', '[contenteditable=""]', '[contenteditable=true]', '[onclick]', ...ROLES.map((role) => `[role=${role}]`)].join()
  const LEFT_OUT = ['SCRIPT', 'STYLE', 'NOSCRIPT', 'TEMPLATE', 'SVG', 'HEAD', 'OBJECT', 'EMBED', 'CANVAS']
  const SET_WHOLE = ['date', 'time', 'datetime-local', 'month', 'week', 'color', 'range']
  const known = (window[Symbol.for('lattice.page')] ??= { last: 0, numbers: new WeakMap(), things: new Map() })
  const plain = (text) => (text ?? '').replace(/\s+/g, ' ').trim()
  const short = (text, most = 200) => (text.length > most ? `${text.slice(0, most)}…` : text)
  const styled = (thing) => thing.ownerDocument.defaultView.getComputedStyle(thing)
  const isField = (thing) => thing.matches('input, textarea')

  function number(thing) {
    if (!known.numbers.has(thing)) {
      known.numbers.set(thing, ++known.last)
      known.things.set(known.last, new WeakRef(thing))
    }
    return known.numbers.get(thing)
  }

  function name(thing) {
    const by = (thing.getAttribute('aria-labelledby') ?? '').split(/\s+/).map((id) => id && thing.getRootNode().getElementById?.(id)?.textContent)
    const label = [...(thing.labels ?? [])].map((label) => label.innerText)
    const found = [thing.getAttribute('aria-label'), by.join(' '), label.join(' '), thing.placeholder, thing.title, thing.alt, thing.name].map(plain)
    return short(found.find(Boolean) ?? '')
  }

  function told(thing) {
    const kind = thing.getAttribute('role') ?? { A: 'link', SELECT: 'list', TEXTAREA: 'text field', SUMMARY: 'button', BUTTON: 'button' }[thing.tagName]
    const state = []
    const say = (is, what) => is && state.push(what)
    say(thing.disabled || thing.getAttribute('aria-disabled') === 'true', 'off limits')
    say(thing.checked || thing.getAttribute('aria-checked') === 'true', 'checked')
    say(thing.getAttribute('aria-selected') === 'true', 'selected')
    say(thing.getAttribute('aria-expanded') === 'true', 'open')
    const mark = (what) => `[${[number(thing), what, ...state].join(' ')}]`
    if (thing.tagName === 'SELECT') {
      const options = [...thing.options].map((option) => plain(option.label))
      return `${mark(`list "${name(thing)}"`)} ${plain(thing.selectedOptions[0]?.label)} (of ${short(options.join(', '), 600)})`
    }
    if (thing.tagName === 'INPUT') {
      if (['button', 'submit', 'reset', 'image'].includes(thing.type)) return `${mark('button')} ${plain(thing.value) || name(thing) || thing.type}`
      if (['checkbox', 'radio'].includes(thing.type)) return `${mark(`${thing.type} "${name(thing)}"`)}`
      const value = thing.type === 'password' ? thing.value && '(filled in)' : short(thing.value)
      return `${mark(`${thing.type === 'text' ? 'text' : `${thing.type}`} field "${name(thing)}"`)} ${value}`
    }
    if (thing.tagName === 'TEXTAREA') return `${mark(`text field "${name(thing)}"`)} ${short(thing.value, 2000)}`
    if (thing.isContentEditable) return `${mark(`text field "${name(thing)}"`)} ${short(plain(thing.innerText), 2000)}`
    const text = plain(thing.innerText)
    const label = text ? '' : name(thing) || plain(thing.querySelector('img[alt], svg title')?.alt ?? thing.querySelector('svg title')?.textContent)
    return [mark(kind ?? 'button'), label].filter(Boolean).join(' ')
  }

  function read() {
    const lines = []
    let line = ''
    let length = 0
    let isCut = false
    const end = () => {
      const text = line.replace(/[^\S\n]+/g, ' ').trim()
      line = ''
      if (!text || text === '-') return
      lines.push(text)
      length += text.length + 1
      isCut = length > MOST
    }
    const inside = (node, isPressed) => {
      const children = node.tagName === 'SLOT' && node.assignedNodes().length > 0 ? node.assignedNodes() : (node.shadowRoot ?? node).childNodes
      for (const child of children) walk(child, isPressed)
    }
    const walk = (node, isPressed) => {
      if (isCut) return
      if (node.nodeType === Node.TEXT_NODE) {
        if (styled(node.parentElement ?? node.getRootNode().host).visibility === 'visible') line += node.data.replace(/\s+/g, ' ')
        return
      }
      if (node.nodeType !== Node.ELEMENT_NODE || LEFT_OUT.includes(node.tagName.toUpperCase())) return
      const style = styled(node)
      if (style.display === 'none') return
      if (node.tagName === 'BR') return end()
      const isBlock = !style.display.startsWith('inline') && style.display !== 'contents'
      const isCell = style.display === 'table-cell'
      if (isCell) line += line.trim() ? ' | ' : ''
      else if (isBlock) end()
      const isHidden = style.visibility !== 'visible'
      const presses = style.cursor === 'pointer' && !isPressed
      const isUsed = !isHidden && (node.matches(USED) || presses) && node.tagName !== 'LABEL'
      if (/^H[1-6]$/.test(node.tagName)) line += `${'#'.repeat(node.tagName[1])} `
      if (style.display === 'list-item') line += '- '
      if (isUsed) line += ` ${told(node)} `
      if (node.tagName === 'IMG' && !isHidden && node.alt) line += ` (picture: ${short(plain(node.alt))}) `
      if (node.tagName === 'IFRAME') {
        let frame
        try {
          frame = node.contentDocument?.body
        } catch {}
        if (frame) walk(frame, false)
        else if (!isHidden && node.offsetWidth > 1) line += ` (a frame of ${node.src.split('/')[2] || 'another page'} that cannot be read) `
      } else if (node.tagName === 'PRE') {
        end()
        lines.push(...node.innerText.split('\n'))
        length += node.innerText.length
        isCut = length > MOST
      } else if (!(isUsed && (node.matches('input, select, textarea') || node.isContentEditable))) inside(node, isPressed || isUsed)
      if (isBlock && !isCell) end()
    }
    if (document.body) walk(document.body, false)
    end()
    return { text: lines.join('\n'), isCut }
  }

  function put(field, text) {
    Object.getOwnPropertyDescriptor(Object.getPrototypeOf(field), 'value').set.call(field, text)
    field.dispatchEvent(new Event('input', { bubbles: true }))
  }

  function watched() {
    if (!known.watches) {
      known.changed = performance.now()
      known.watches = new MutationObserver(() => (known.changed = performance.now()))
      known.watches.observe(document, { subtree: true, childList: true, characterData: true, attributes: true })
    }
    return performance.now() - known.changed
  }

  function framed(thing) {
    const { left, top, width, height } = thing.getBoundingClientRect()
    const at = { left, top, width, height }
    for (let frame = thing.ownerDocument.defaultView.frameElement; frame; frame = frame.ownerDocument.defaultView.frameElement) {
      const around = frame.getBoundingClientRect()
      at.left += around.left + frame.clientLeft
      at.top += around.top + frame.clientTop
    }
    return at
  }

  function point(thing) {
    const inside = thing.getBoundingClientRect()
    let hit = thing.ownerDocument.elementFromPoint(inside.left + inside.width / 2, inside.top + inside.height / 2)
    while (hit?.shadowRoot && hit !== thing) {
      const deeper = hit.shadowRoot.elementFromPoint(inside.left + inside.width / 2, inside.top + inside.height / 2)
      if (!deeper || deeper === hit) break
      hit = deeper
    }
    const { left, top, width, height } = framed(thing)
    const isReachable = width > 0 && height > 0 && !!hit && (thing.contains(hit) || thing.getRootNode().host === hit || [...(thing.labels ?? [])].some((label) => label.contains(hit)))
    return { x: left + width / 2, y: top + height / 2, isReachable }
  }

  function size(thing) {
    if (!thing) return { part: [0, 0, document.documentElement.scrollWidth, document.documentElement.scrollHeight] }
    const { left, top, width, height } = framed(thing)
    return { part: [left + scrollX, top + scrollY, width, height] }
  }

  function press(key, thing) {
    const page = thing?.ownerDocument ?? document
    const on = page.activeElement ?? page.body
    const held = key.split(/(?<=.)\+/)
    key = held.pop()
    const holds = (name) => held.some((one) => one.toLowerCase() === name)
    const added = { ctrlKey: holds('control'), altKey: holds('alt'), shiftKey: holds('shift'), metaKey: holds('meta') }
    const event = (kind) => new KeyboardEvent(kind, { ...added, key, code: key === ' ' ? 'Space' : key, bubbles: true, cancelable: true, composed: true })
    const goes = on.dispatchEvent(event('keydown'))
    if (goes && key === 'Enter') {
      if (on.matches('input') && on.form) on.form.requestSubmit()
      else if (on.matches('a, button, summary')) on.click()
    }
    on.dispatchEvent(event('keyup'))
  }

  const acts = {
    click(thing) {
      const { left, top, width, height } = thing.getBoundingClientRect()
      const at = { bubbles: true, cancelable: true, composed: true, view: thing.ownerDocument.defaultView, clientX: left + width / 2, clientY: top + height / 2, button: 0 }
      thing.dispatchEvent(new PointerEvent('pointerover', at))
      thing.dispatchEvent(new MouseEvent('mouseover', at))
      thing.dispatchEvent(new PointerEvent('pointerdown', { ...at, buttons: 1, isPrimary: true }))
      if (thing.dispatchEvent(new MouseEvent('mousedown', { ...at, buttons: 1 }))) thing.focus({ preventScroll: true })
      thing.dispatchEvent(new PointerEvent('pointerup', { ...at, isPrimary: true }))
      thing.dispatchEvent(new MouseEvent('mouseup', at))
      thing.click()
    },
    hover(thing) {
      thing.dispatchEvent(new PointerEvent('pointerover', { bubbles: true, composed: true }))
      for (const kind of ['mouseover', 'mouseenter', 'mousemove']) thing.dispatchEvent(new MouseEvent(kind, { bubbles: kind !== 'mouseenter', composed: true }))
    },
    focus: (thing) => thing?.focus({ preventScroll: true }),
    point,
    pair(thing) {
      const target = known.things.get(asked.to)?.deref()
      if (!thing || !target?.isConnected) return 'Say in at what to drag and in to where, with their numbers on the page'
      const middle = (one) => {
        const { left, top, width, height } = framed(one)
        return [left + width / 2, top + height / 2]
      }
      const ends = [thing, target].map(middle)
      const fits = ends.every(([x, y]) => x > 0 && y > 0 && x < innerWidth && y < innerHeight)
      return fits ? { ends } : 'Both must fit on the screen at once to drag one to the other'
    },
    size,
    type(thing) {
      const text = asked.text ?? ''
      if (thing.tagName === 'SELECT') {
        const option = [...thing.options].find((option) => [plain(option.label), option.value].includes(text))
        if (!option) return `The list has no "${text}"`
        thing.value = option.value
        thing.dispatchEvent(new Event('input', { bubbles: true }))
        thing.dispatchEvent(new Event('change', { bubbles: true }))
        return
      }
      if (thing.type === 'file') return 'Only the person can choose a file here'
      if (!isField(thing) && !thing.isContentEditable) return `Number ${asked.at} is not a text field`
      if (thing.disabled || thing.readOnly) return 'This field cannot be changed'
      const page = thing.ownerDocument
      thing.focus({ preventScroll: true })
      if (isField(thing)) {
        if (SET_WHOLE.includes(thing.type)) put(thing, text)
        else {
          thing.select()
          page.execCommand(text ? 'insertText' : 'delete', false, text)
          if (thing.value !== text) put(thing, text)
        }
        thing.dispatchEvent(new Event('change', { bubbles: true }))
      } else {
        page.getSelection().selectAllChildren(thing)
        page.execCommand(text ? 'insertText' : 'delete', false, text)
      }
      if (asked.enter) press('Enter', thing)
    },
    press: (thing) => press(asked.text || 'Enter', thing),
    scroll(thing) {
      if (thing) return
      let on = document.elementFromPoint(innerWidth / 2, innerHeight / 2)
      while (on && !(on.scrollHeight > on.clientHeight + 1 && ['auto', 'scroll'].includes(styled(on).overflowY))) on = on.parentElement
      on ??= document.scrollingElement
      on.scrollBy(0, on.clientHeight * 0.9)
    },
  }

  const quiet = watched()
  if (asked.do === 'quiet') return { quiet }
  if (asked.do) {
    const thing = known.things.get(asked.at)?.deref()
    const isGone = !thing?.isConnected
    if (isGone && (asked.at || ['click', 'type', 'hover', 'point'].includes(asked.do))) return { problem: `Nothing on the page has the number ${asked.at ?? ''} now. Read the page again` }
    if (thing?.disabled) return { problem: `Number ${asked.at} is switched off on the page` }
    if (thing?.tagName === 'SELECT' && asked.do === 'point') return { problem: `Number ${asked.at} is a list. Use type with the name of the option` }
    thing?.scrollIntoView({ block: 'center', behavior: 'instant' })
    if (thing && asked.do === 'press') thing.focus({ preventScroll: true })
    const done = acts[asked.do](thing)
    if (typeof done === 'string') return { problem: done }
    return done ?? {}
  }
  return { title: document.title, url: location.href, ...read() }
}
