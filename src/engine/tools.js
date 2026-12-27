{
  let line;
  window.latticeHear = (text) => line.onmessage({ data: text });
  addEventListener("pointerdown", () => latticeSay('{"focus":true}'), true);
  window.WebSocket = class {
    constructor() {
      line = this;
      import("devtools://devtools/bundled/core/protocol_client/protocol_client.js").then(({ InspectorBackend: { inspectorBackend } }) => {
        const events = [...inspectorBackend.agentPrototypes.keys()].flatMap((domain) => [...inspectorBackend.getOrCreateEventParameterNamesForDomain(domain).keys()].map((name) => (name.includes(".") ? name : `${domain}.${name}`)));
        latticeSay(JSON.stringify({ events }));
        this.onopen();
      });
    }
    send(text) {
      latticeSay(text);
    }
    close() {}
  };
}