(() => {
  class Kept {
    #items = new Map();
    get length() {
      return this.#items.size;
    }
    key(at) {
      return [...this.#items.keys()][at] ?? null;
    }
    getItem(name) {
      return this.#items.get(String(name)) ?? null;
    }
    setItem(name, value) {
      this.#items.set(String(name), String(value));
    }
    removeItem(name) {
      this.#items.delete(String(name));
    }
    clear() {
      this.#items.clear();
    }
  }
  for (const name of ["localStorage", "sessionStorage"]) Object.defineProperty(window, name, { value: new Kept() });
  Object.defineProperty(Document.prototype, "execCommand", { value: () => false });
})();
