import test from "node:test";
import assert from "node:assert/strict";
import { randomUUID, verify, createPublicKey } from "node:crypto";
import { accept, answer, consult, endpoint, handshake, identity, liveTalk, transact } from "../src/neo-client.mjs";

const url = "wss://mini.example.ts.net";
const token = randomUUID();
const device = identity();
const version = "0.19.0";
const challenge = { nonce: randomUUID(), ts: Date.now() };
const grant = { role: "operator", scopes: ["operator.talk", "operator.read"], deviceToken: token };
const hello = { type: "hello-ok", protocol: 4, auth: grant };
const question = "¿Qué día es hoy?";
const final = { state: "final", message: { role: "assistant", content: [
  { type: "thinking", text: "hidden" }, { type: "text", text: "Una\nrespuesta." }
] } };

test("the address must be the TLS root of one private tailnet host", () => {
  for (const bad of [url + "/other", url + "?query", "http://example.ts.net", url + ":8080",
    "wss://user@a.b.ts.net", url + ".example.org", "ws://mini.example.ts.net", url + "/..",
    "wss://127.0.0.1", "wss://localhost", "wss://a.b.ts.net\n"]) assert.throws(() => endpoint(bad));
  assert.equal(endpoint(url + "/"), url + "/");
});

test("protocol v4 signs the challenge with the right role and no general credential", () => {
  for (const pair of [true, false]) {
    const data = handshake(device, token, pair, challenge, version);
    const { id, mode } = data.client;
    assert.deepEqual(Object.keys(data.auth), [pair ? "bootstrapToken" : "deviceToken"]);
    assert.deepEqual(data.scopes, ["operator.read", "operator.talk"]);
    assert.equal(data.role, "operator");
    assert.equal(data.client.platform, "windows");
    const payload = ["v3", device.id, id, mode, data.role, data.scopes.join(","),
      String(challenge.ts), token, challenge.nonce, "windows", "legion"].join("|");
    assert.ok(verify(null, Buffer.from(payload), createPublicKey(device.key),
      Buffer.from(data.device.signature, "base64url")));
    assert.deepEqual(data.commands, []);
    assert.throws(() => handshake(device, token, pair, { nonce: "x", ts: -1 }, version));
  }
});

test("additional grants and scope upgrades never reach storage", () => {
  const pair = { ...hello, auth: { role: "node", scopes: [], deviceToken: randomUUID(), deviceTokens: [grant] } };
  assert.throws(() => accept(pair, true), /scope/);
  assert.equal(accept(hello, true), token);
  for (const scope of ["operator.write", "operator.admin", "operator.approvals", "operator.talk.secrets"]) {
    const wide = { ...grant, scopes: [...grant.scopes, scope] };
    assert.throws(() => accept({ ...hello, auth: wide }, false));
    assert.throws(() => accept({ ...hello, auth: wide }, true));
    assert.throws(() => accept({ ...pair, auth: { ...pair.auth, deviceTokens: [wide] } }, true));
  }
  assert.throws(() => accept({ ...pair, auth: { ...pair.auth, deviceTokens: [grant, grant] } }, true));
  assert.throws(() => accept({ ...hello, protocol: 3 }, false));
});

test("isolate turns and ignore unrelated sessions, thought blocks and tool results", () => {
  for (const bad of ["", " ", "a\nb", "c\u202ed", "x".repeat(121)]) assert.throws(() => consult(bad));
  const one = consult(question), two = consult(question);
  assert.notEqual(one.callId, two.callId);
  assert.notEqual(one.sessionKey, two.sessionKey);
  assert.equal(one.args.question, question);
  const event = { ...final, sessionKey: one.sessionKey, runId: "run1" };
  assert.equal(answer(event, two.sessionKey, "run1"), undefined);
  assert.equal(answer(event, one.sessionKey, "run2"), undefined);
  assert.equal(answer(event, one.sessionKey, "run1"), "Una respuesta.");
  assert.throws(() => answer({ ...event, message: { role: "tool", content: "x" } }, one.sessionKey, "run1"));
  assert.throws(() => answer({ ...event, state: "error" }, one.sessionKey, "run1"));
});

function fake(mode = "ask") {
  const handlers = {}, sent = [];
  let cancel;
  const socket = {
    addEventListener(name, fn) { handlers[name] = fn; },
    send(data) { sent.push(JSON.parse(data)); },
    close() {}
  };
  const result = transact({ url, token, device, question, mode, version, makeSocket: () => socket,
    cancel: new Promise(r => { cancel = r; }) });
  const frame = data => handlers.message({ data: JSON.stringify(data) });
  frame({ type: "event", event: "connect.challenge", payload: challenge });
  const ack = (payload, i = 0) => frame({ type: "res", id: sent[i].id, ok: true, payload });
  if (mode !== "pair") ack(hello);
  const sessionKey = sent[1]?.params.sessionKey;
  return { sent, result, frame, ack, cancel, sessionKey, disconnect: handlers.close };
}

test("check has no side effects on the agent and pairing requires the exact request", async () => {
  const check = fake("check");
  assert.equal(await check.result, "ready " + device.id);
  assert.deepEqual(check.sent.map(x => x.method), ["connect"]);
  const pair = fake("pair"), requestId = randomUUID();
  pair.frame({ type: "res", id: pair.sent[0].id, ok: false, error: {
    details: { code: "PAIRING_REQUIRED", requestId } } });
  assert.equal(await pair.result, "pending " + device.id + " " + requestId);
});

test("chat terminal events may race the acknowledgment but cannot change the approved target", async () => {
  for (const early of [false, true]) {
    const { frame, ack, result, sent, sessionKey } = fake();
    const chat = () => frame({ type: "event", event: "chat", payload: { ...final, sessionKey, runId: "x" } });
    if (early) chat();
    ack({ agentId: "main", agentSessionKey: sessionKey, runId: "x" }, 1);
    if (!early) chat();
    assert.equal(await result, "ok Una respuesta.");
    assert.deepEqual(sent.map(x => x.method), ["connect", "talk.client.toolCall"]);
  }
  const wrong = fake();
  wrong.ack({ agentId: "main", agentSessionKey: "agent:main:main", runId: "x" }, 1);
  await assert.rejects(wrong.result, /target/);
});

test("a lost connection never resends, cancellation addresses only the current session", async () => {
  const lost = fake();
  lost.disconnect();
  await assert.rejects(lost.result, /interrupted/);
  assert.equal(lost.sent.length, 2);
  for (const aborted of [false, true]) {
    const { cancel, sent, result, sessionKey, ack } = fake();
    cancel();
    await Promise.resolve();
    assert.equal(sent[2].method, "talk.client.steer");
    assert.deepEqual(sent[2].params, { sessionKey, text: "Cancelar", mode: "cancel" });
    ack({ ok: true, mode: "cancel", sessionKey, aborted }, 2);
    await assert.rejects(result, aborted ? /aborted/ : /cancelled/);
  }
});


function relay(probe = false) {
  const handlers = {}, sent = [], output = [];
  let resume;
  const lines = {
    [Symbol.asyncIterator]() { return this; },
    next() { return new Promise(r => { resume = r; }); }
  };
  const makeSocket = () => ({
    addEventListener(name, fn) { handlers[name] = fn; },
    send(data) { sent.push(JSON.parse(data)); },
    close() {}
  });
  const result = liveTalk({ url, token, device, version, probe, emit: line => output.push(line), lines, makeSocket });
  const frame = data => handlers.message({ data: JSON.stringify(data) });
  const ack = (payload, i = sent.length - 1) => frame({ type: "res", id: sent[i].id, ok: true, payload });
  const relaySessionId = randomUUID();
  const event = (type, extra) => frame({ type: "event", event: "talk.event", payload: { type, relaySessionId, ...extra } });
  frame({ type: "event", event: "connect.challenge", payload: challenge });
  ack(hello);
  const init = (overrides = {}) => ack({ relaySessionId, mode: "realtime", transport: "gateway-relay",
    brain: "agent-consult", provider: "google", audio: { inputEncoding: "pcm16", inputSampleRateHz: 24000,
    outputEncoding: "pcm16", outputSampleRateHz: 24000 }, ...overrides }, 1);
  return { sent, result, event, frame, ack, init, output, input: value => resume({ value, done: value === undefined }) };
}

test("silent live probe must append exactly 20 ms of zeros and confirm close", async () => {
  const r = relay(true);
  r.event("ready");
  r.init();
  assert.equal(r.sent[2].method, "talk.session.appendAudio");
  assert.deepEqual(Buffer.from(r.sent[2].params.audioBase64,"base64"), Buffer.alloc(960));
  r.ack({ok:true});
  assert.equal(r.sent.at(-1).method, "talk.session.close");
  r.ack({ok:true});
  assert.equal(await r.result,"verified");
  assert.deepEqual(r.output, []);
});

test("no microphone until relay is ready, no cross-talk or stale clear, echo marks only after playback", async () => {
  const r = relay();
  r.init();
  r.event("ready",{relaySessionId:randomUUID()});
  assert.deepEqual(r.output,[]);
  r.event("ready");
  const data = Buffer.alloc(960, 42);
  r.input("pcm " + data.toString("hex"));
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(r.sent.at(-1).params.audioBase64, data.toString("base64"));
  r.ack({});
  r.event("audio",{audioBase64:"AAAAAA==",talkEvent:{turnId:"1"}});
  r.event("clear",{talkEvent:{turnId:"0"}});
  r.event("mark",{markName:"frame"});
  assert.deepEqual(r.output, ["ready","pcm 00000000","mark 1"]);
  assert.equal(r.sent.length,3);
  r.input("mark 1");
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(r.sent.at(-1).method,"talk.session.acknowledgeMark");
  r.event("clear",{talkEvent:{turnId:"1"}});
  assert.equal(r.output.at(-1),"clear");
  r.input();
  await new Promise(resolve => setImmediate(resolve));
  assert.equal(r.sent.at(-1).method,"talk.session.close");
  r.ack({});
  assert.equal(await r.result,"closed");
});

test("wrong provider, transport or sample rate never opens capture",async()=>{
  for (const spec of [{provider:"unexpected"},{transport:"webrtc"},{audio:{inputSampleRateHz:16000}}]) {
    const r=relay();
    r.init(spec);
    r.ack({});
    await assert.rejects(r.result,/target/);
    assert.deepEqual(r.output,[]);
  }
});

test("a provider failure cannot start a second call or expose the diagnostic",async()=>{
  const r=relay();
  r.event("error",{message:token});
  r.init();
  assert.equal(r.sent.at(-1).method,"talk.session.close");
  r.ack({});
  await assert.rejects(r.result,/^Error: model$/);
  assert.deepEqual(r.output,[]);
});

test("only an isolated agent consult is allowed and unrelated replies never reach the relay",async()=>{
  const r=relay();
  r.init();
  r.event("ready");
  r.event("toolCall",{name:"openclaw_agent_control",callId:"bad"});
  assert.ok(r.sent.at(-1).params.result.error);
  const task={name:"openclaw_agent_consult",callId:"ok",args:{question,tool:"ignored"}};
  r.event("toolCall",task);
  r.event("toolCall",task);
  const {sessionKey}=r.sent[1].params;
  assert.equal(r.sent.length,4);
  assert.equal(r.sent[3].method,"talk.client.toolCall");
  assert.equal(r.sent[3].params.sessionKey,sessionKey);
  assert.equal(r.sent[3].params.args.tool,undefined);
  r.ack({agentId:"main",agentSessionKey:sessionKey,runId:"ours"});
  const chat=runId=>r.frame({type:"event",event:"chat",payload:{...final,sessionKey,runId}});
  chat("theirs");
  assert.equal(r.sent.length,4);
  chat("ours");
  assert.equal(r.sent.at(-1).method,"talk.session.submitToolResult");
  assert.deepEqual(r.sent.at(-1).params.result,{text:"Una respuesta."});
  r.event("close");
  assert.equal(await r.result,"closed");
});

test("long questions are only accepted for opt-in conversation turns", () => {
  const long = "á".repeat(500);
  assert.throws(() => consult(long));
  assert.equal(consult(long, true).args.question, long);
  assert.throws(() => consult(long + "a", true));
  assert.throws(() => consult("hola\ntexto", true));
});

test("a 20-second burst keeps marks and a congested mic recovers without closing", async () => {
  const r = relay();
  r.init();
  r.event("ready");
  const audioBase64 = Buffer.alloc(960, 42).toString("base64");
  for (let i = 1; i <= 1000; i++) {
    r.event("audio", { audioBase64, talkEvent: { turnId: "1" } });
    r.event("mark", { markName: "packet" + i });
  }
  assert.equal(r.output.at(-1), "mark 1000");
  assert.equal(r.output.length, 2001);
  const tick = () => new Promise(resolve => setImmediate(resolve));
  const packet = "pcm " + "01".repeat(960);
  for (let i = 0; i < 110; i++) {
    r.input(packet);
    await tick();
  }
  assert.equal(r.sent.length, 62);
  for (let i = 2; i < 62; i++) r.ack({}, i);
  r.input(packet);
  await tick();
  assert.equal(r.sent.at(-1).params.timestamp, 2200);
  r.ack({});
  r.input("mark 1000");
  await tick();
  assert.equal(r.sent.at(-1).params.markName, "packet1000");
  r.ack({});
  r.input();
  await tick();
  assert.equal(r.sent.at(-1).method, "talk.session.close");
  r.ack({});
  assert.equal(await r.result, "closed");
});
