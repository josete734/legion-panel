// Embedded in the Windows executable. No files, environment credentials, HTTP
// fallback, shared gateway token, transcript log or executable replies.
import { createHash, createPrivateKey, createPublicKey, generateKeyPairSync, randomUUID, sign } from "node:crypto";
import { createInterface } from "node:readline";

const scopes = ["operator.read", "operator.talk"];
const encoded = /^[A-Za-z0-9_-]{16,512}$/;
const uuid = /^[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$/;
const fail = (code = "invalid") => { throw new Error(code); };
const allowedErrors = new Set(["invalid", "network", "timeout", "rejected", "pairing",
  "scope", "unavailable", "interrupted", "cancelled", "aborted", "target", "handshake",
  "denied", "consult", "busy", "model", "expired"]);

export function endpoint(url) {
  if (typeof url !== "string" ||
      !/^wss:\/\/[a-z0-9][a-z0-9-]{0,62}\.[a-z0-9][a-z0-9-]{0,62}\.ts\.net\/?$/.test(url) ||
      new URL(url).href !== url.replace(/\/?$/, "/")) fail();
  return url;
}

export function identity(privateBytes) {
  if (privateBytes !== undefined && !encoded.test(privateBytes)) fail();
  const key = privateBytes === undefined
    ? generateKeyPairSync("ed25519").privateKey
    : createPrivateKey({ key: Buffer.from(privateBytes, "base64url"), format: "der", type: "pkcs8" });
  if (key.asymmetricKeyType !== "ed25519") fail();
  const publicKey = createPublicKey(key).export({ format: "jwk" }).x;
  const id = createHash("sha256").update(Buffer.from(publicKey, "base64url")).digest("hex");
  return { id, publicKey, key };
}

export function handshake(device, token, pairing, challenge, version) {
  const { id, publicKey, key } = device;
  const { nonce, ts } = challenge ?? {};
  if (typeof token !== "string" || !encoded.test(token) || typeof nonce !== "string" ||
      !encoded.test(nonce) || !Number.isSafeInteger(ts) || ts < 0) fail("handshake");
  // The profile authorizes both roles. This Windows client requests only
  // the operator role. It has no node surface, commands or node token.
  const role = "operator";
  const requested = scopes;
  const client = {
    id: "gateway-client", mode: "ui",
    displayName: "Legion Panel - Neo",
    version, platform: "windows", deviceFamily: "legion"
  };
  const payload = ["v3", id, client.id, client.mode, role, requested.join(","),
    String(ts), token, nonce, client.platform, client.deviceFamily].join("|");
  const signature = sign(null, Buffer.from(payload), key).toString("base64url");
  return {
    minProtocol: 4, maxProtocol: 4, client, role, scopes: requested,
    caps: [], permissions: {}, commands: [], locale: "es-ES",
    auth: pairing ? { bootstrapToken: token } : { deviceToken: token },
    device: { id, publicKey, signedAt: ts, nonce, signature }
  };
}

function exact(list, expected) {
  return Array.isArray(list) && list.length === expected.length && expected.every(x => list.includes(x));
}

export function accept(hello, pairing) {
  if (hello?.type !== "hello-ok" || hello.protocol !== 4) fail("handshake");
  const auth = hello.auth;
  if (auth?.deviceTokens !== undefined && !exact(auth.deviceTokens, [])) fail("scope");
  if (auth?.role !== "operator" || !exact(auth.scopes, scopes)) fail("scope");
  if (pairing && (typeof auth.deviceToken !== "string" || !encoded.test(auth.deviceToken))) fail("scope");
  return auth.deviceToken;
}

export function consult(question, conversation = false) {
  if (typeof question !== "string" || !question.trim() || Array.from(question).length > (conversation ? 500 : 120) ||
      /[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]/u.test(question)) fail();
  return {
    sessionKey: "agent:main:legion-voice-" + randomUUID(), callId: randomUUID(),
    name: "openclaw_agent_consult",
    args: { question, responseStyle: "Responde en español, en texto plano y en dos frases breves. No ejecutes acciones ni envíes mensajes." }
  };
}

export function answer(event, sessionKey, runId) {
  if (!runId || event?.sessionKey !== sessionKey || event.runId !== runId) return;
  if (event.state === "aborted" || event.state === "error") fail("model");
  if (event.state !== "final") return;
  const msg = event.message;
  if (msg?.role !== "assistant") fail();
  const raw = typeof msg.content === "string" ? msg.content : msg.content
    ?.filter(x => x?.type === "text" && typeof x.text === "string").map(x => x.text).join(" ");
  if (!raw || raw.length > 16384) fail();
  const clean = raw.replace(/[ \n\t\r]+/g, " ").trim();
  if (!clean || /[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]/u.test(clean)) fail();
  return Array.from(clean).slice(0, 721).join("");
}

// Each connection is single purpose. No automatic reconnect or resend.
export function transact({ url, device, token, mode, question, version, dialog, cancel, makeSocket = u => new WebSocket(u) }) {
  const pairing = mode === "pair";
  if (!["pair", "ask", "check"].includes(mode)) fail();
  const call = mode === "ask" ? consult(question, dialog !== undefined) : undefined;
  if (dialog !== undefined) {
    if (!call || !uuid.test(dialog)) fail();
    call.sessionKey = "agent:main:legion-voice-" + dialog;
  }
  const socket = makeSocket(endpoint(url));
  return new Promise((resolve, reject) => {
    let done = false, connectId, callId, stopId, runId, early, stopping;
    let timer = setTimeout(() => stop("timeout"), 12000);
    function finish(error, result) {
      if (done) return;
      done = true;
      clearTimeout(timer);
      try { socket.close(); } catch {}
      if (error) reject(new Error(error));
      else resolve(result);
    }
    function request(method, params) {
      const id = randomUUID();
      socket.send(JSON.stringify({ type: "req", id, method, params }));
      return id;
    }
    function stop(why) {
      if (done || stopping) return;
      stopping = why;
      if (!callId) return finish(why);
      clearTimeout(timer);
      timer = setTimeout(() => finish(why), 1200);
      try {
        stopId = request("talk.client.steer", { sessionKey: call.sessionKey, text: "Cancelar", mode: "cancel" });
      } catch { finish(why); }
    }
    cancel?.then(() => stop("cancelled"), () => stop("cancelled"));
    function onChat(p) {
      if (!callId || p?.sessionKey !== call.sessionKey || stopping) return;
      if (!runId) {
        if (["final", "aborted", "error"].includes(p.state)) early = p;
        return;
      }
      const text = answer(p, call.sessionKey, runId);
      if (text) finish(null, "ok " + text);
    }
    function frame(f) {
      if (!f || typeof f !== "object") fail();
      if (!connectId) {
        if (f.type !== "event" || f.event !== "connect.challenge") fail("handshake");
        connectId = request("connect", handshake(device, token, pairing, f.payload, version));
        return;
      }
      if (f.type === "event" && f.event === "chat") return onChat(f.payload);
      if (f.type !== "res" || !f.id) return;
      const p = f.payload;
      if (stopping) {
        if (f.id === stopId) {
          const aborted = f.ok === true && p?.ok === true && p.mode === "cancel" &&
            p.sessionKey === call.sessionKey && p.aborted === true;
          finish(aborted ? "aborted" : stopping);
        }
        return;
      }
      if (f.id === connectId && !callId) {
        if (f.ok !== true) {
          const details = f.error?.details;
          if (pairing && details?.code === "PAIRING_REQUIRED" && uuid.test(details.requestId)) {
            return finish(null, "pending " + device.id + " " + details.requestId);
          }
          fail(details?.code === "PAIRING_REQUIRED" ? "pairing" : "rejected");
        }
        const grant = accept(p, pairing);
        if (pairing) {
          const privateKey = device.key.export({ type: "pkcs8", format: "der" }).toString("base64url");
          const data = Buffer.from(JSON.stringify({ url, privateKey, token: grant })).toString("base64url");
          return finish(null, "paired " + device.id + " " + data);
        }
        if (!call) return finish(null, "ready " + device.id);
        clearTimeout(timer);
        timer = setTimeout(() => stop("timeout"), 48000);
        callId = request("talk.client.toolCall", call);
      } else if (f.id === callId && !runId) {
        if (f.ok !== true) {
          const code = f.error?.code;
          fail(code === "FORBIDDEN" || code === "UNAUTHORIZED" ? "denied" :
            code === "UNAVAILABLE" ? "busy" : "consult");
        }
        if (p?.agentId !== "main" || p.agentSessionKey !== call.sessionKey ||
            typeof p.runId !== "string" || !p.runId) fail("target");
        runId = p.runId;
        if (early) onChat(early);
      }
    }
    socket.addEventListener("message", e => {
      if (done) return;
      try {
        if (typeof e.data !== "string" || e.data.length > 2_000_000) fail();
        frame(JSON.parse(e.data));
      } catch (e) { finish(allowedErrors.has(e.message) ? e.message : "invalid"); }
    });
    const lost = () => finish(stopping || (callId ? "interrupted" : "network"));
    socket.addEventListener("error", lost);
    socket.addEventListener("close", lost);
  });
}


// Gateway relay only. Never accept a direct provider URL or credentials.
// The renderer sees PCM and fixed status words, never transcripts or tool data.
export function liveTalk({ url, token, device, version, lines, emit, probe = false,
    makeSocket = u => new WebSocket(u) }) {
  const socket = makeSocket(endpoint(url));
  const sessionKey = "agent:main:legion-voice-" + randomUUID();
  return new Promise((resolve, reject) => {
    let done = false, connect, create, relay, ready, close, reason, activeTurn, consultRun;
    let frames = 0, mark = 0, lastMark = 0;
    const pending = new Map(), marks = new Map(), early = [], seen = new Set();
    let timer = setTimeout(() => stop("timeout"), 18000);
    function finish(error) {
      if (done) return;
      done = true;
      clearTimeout(timer);
      try { socket.close(); } catch {}
      if (error) reject(new Error(error));
      else resolve(probe ? "verified" : "closed");
    }
    function send(method, params) {
      if (pending.size >= 96 || socket.bufferedAmount > 131072) fail("busy");
      const id = randomUUID();
      socket.send(JSON.stringify({ type: "req", id, method, params }));
      pending.set(id, method);
      return id;
    }
    function command(method, args = {}) {
      return send("talk.session." + method, { sessionId: relay, ...args });
    }
    function stop(error) {
      if (done || close) return;
      reason = error;
      if (!relay) return finish(error || "cancelled");
      clearTimeout(timer);
      timer = setTimeout(() => finish(error || "timeout"), 1100);
      try {
        if (consultRun) send("talk.client.steer", { sessionKey, text: "Cancelar", mode: "cancel" });
        close = command("close");
      } catch { finish(error || "interrupted"); }
    }
    function output(line) {
      if (!probe && emit(line) === false) fail("busy");
    }
    function append(bytes) {
      const timestamp = frames++ * 20;
      // Do not play catch-up with stale microphone data. Keep headroom for
      // playback marks, interrupts, tool replies and the session close.
      if (!probe && (pending.size >= 60 || socket.bufferedAmount > 96000)) return;
      command("appendAudio", { audioBase64: bytes.toString("base64"), timestamp });
    }
    async function input() {
      for await (const line of lines) {
        if (done || close) return;
        if (!ready || probe || typeof line !== "string" || line.length > 2000) fail();
        if (/^pcm [0-9a-f]{1920}$/.test(line)) append(Buffer.from(line.slice(4), "hex"));
        else if (/^mark [0-9]{1,9}$/.test(line)) {
          const index = Number(line.slice(5));
          if (index <= lastMark) continue;
          const markName = marks.get(index);
          if (!markName) fail();
          marks.delete(index);
          command("acknowledgeMark", { markName });
        } else fail();
      }
      stop();
    }
    function result(callId, value) {
      command("submitToolResult", { callId, result: value });
    }
    function chat(p) {
      const job = consultRun;
      if (!job || p?.sessionKey !== sessionKey) return;
      if (!job.runId) {
        if (["final", "aborted", "error"].includes(p.state)) job.early = p;
        return;
      }
      const text = answer(p, sessionKey, job.runId);
      if (text) {
        result(job.callId, { text });
        consultRun = undefined;
      }
    }
    function event(p) {
      if (p?.relaySessionId !== relay) return;
      switch (p.type) {
        case "ready":
          if (ready) return;
          ready = true;
          clearTimeout(timer);
          timer = setTimeout(() => stop("timeout"), probe ? 6000 : 600000);
          if (probe) append(Buffer.alloc(960));
          else output("ready");
          break;
        case "audio": {
          if (probe) return;
          const turn = p.talkEvent?.turnId;
          if (!ready || typeof turn !== "string" || !turn || typeof p.audioBase64 !== "string" ||
              p.audioBase64.length > 256000) fail();
          const pcm = Buffer.from(p.audioBase64, "base64");
          if (!pcm.length || pcm.length % 2 || pcm.toString("base64") !== p.audioBase64) fail();
          activeTurn = turn;
          for (let i = 0; i < pcm.length; i += 960)
            output("pcm " + pcm.subarray(i, i + 960).toString("hex"));
          break;
        }
        case "mark":
          if (typeof p.markName !== "string" || !p.markName || marks.size >= 4096) fail();
          marks.set(++mark, p.markName);
          output("mark " + mark);
          break;
        case "clear":
          if (p.talkEvent?.turnId && p.talkEvent.turnId !== activeTurn) return;
          marks.clear();
          lastMark = mark;
          activeTurn = undefined;
          output("clear");
          break;
        case "toolCall": {
          if (probe) return stop("rejected");
          const { name, callId, args } = p;
          if (typeof callId !== "string" || !callId || callId.length > 256 || seen.size > 64) fail();
          if (seen.has(callId)) return;
          seen.add(callId);
          if (name !== "openclaw_agent_consult" || consultRun || typeof args?.question !== "string" ||
              !args.question.trim() || args.question.length > 1500)
            return result(callId, { error: "Solo se admiten consultas de voz." });
          const id = send("talk.client.toolCall", { sessionKey, relaySessionId: relay, callId, name,
            args: { question: args.question, responseStyle: "Contesta brevemente en español. No ejecutes acciones ni envíes mensajes." } });
          consultRun = { id, callId };
          break;
        }
        case "toolCallCancelled":
          if (consultRun && consultRun.callId === p.callId) consultRun = undefined;
          break;
        case "error": stop("model"); break;
        case "close": finish(p.reason === "error" || probe ? "interrupted" : undefined); break;
      }
    }
    function frame(f) {
      if (!connect) {
        if (f.type !== "event" || f.event !== "connect.challenge") fail("handshake");
        connect = send("connect", handshake(device, token, false, f.payload, version));
        return;
      }
      const p = f.payload;
      if (close) {
        if (f.type === "res" && f.id === close) finish(reason || (f.ok === true ? undefined : "rejected"));
        return;
      }
      if (f.type === "event" && f.event === "chat") return chat(p);
      if (f.type === "event" && f.event === "talk.event") {
        if (relay) return event(p);
        if (create && early.length < 8 && ["ready","error","close"].includes(p?.type))
          early.push({ type: p.type, relaySessionId: p.relaySessionId, reason: p.reason });
        return;
      }
      if (f.type !== "res" || !pending.has(f.id)) return;
      const method = pending.get(f.id);
      pending.delete(f.id);
      if (f.ok !== true) fail(f.error?.code === "FORBIDDEN" ? "denied" : "rejected");
      if (f.id === connect) {
        accept(p, false);
        create = send("talk.session.create", { mode: "realtime", transport: "gateway-relay",
          brain: "agent-consult", sessionKey });
      } else if (f.id === create) {
        if (typeof p?.relaySessionId !== "string" || !p.relaySessionId) fail("target");
        relay = p.relaySessionId;
        if (p.transport !== "gateway-relay" || p.mode !== "realtime" || p.brain !== "agent-consult" ||
            p.provider !== "google" || !["input","output"].every(side =>
              p.audio?.[side+"Encoding"] === "pcm16" && p.audio[side+"SampleRateHz"] === 24000)) fail("target");
        for (const e of early) if (!done && !close) event(e);
      } else if (probe && method === "talk.session.appendAudio") {
        stop();
      } else if (consultRun && f.id === consultRun.id) {
        if (p?.agentId !== "main" || p.agentSessionKey !== sessionKey || !p.runId) fail("target");
        consultRun.runId = p.runId;
        if (consultRun.early) chat(consultRun.early);
      }
    }
    socket.addEventListener("message", e => {
      if (done) return;
      try {
        if (typeof e.data !== "string" || e.data.length > 1000000) fail();
        frame(JSON.parse(e.data));
      } catch (e) { stop(allowedErrors.has(e.message) ? e.message : "invalid"); }
    });
    const lost = () => finish(relay ? "interrupted" : "network");
    socket.addEventListener("error", lost);
    socket.addEventListener("close", lost);
    input().catch(() => stop("invalid"));
  });
}

async function main(version, limit) {
  const lines = createInterface({ input: process.stdin, terminal: false, crlfDelay: Infinity })[Symbol.asyncIterator]();
  async function line() {
    const { value, done } = await lines.next();
    if (done || !value || value.length > 2048) fail();
    return value;
  }
  const mode = await line();
  if (mode === "pair") {
    const device = identity();
    const url = await line(), token = await line();
    const pair = () => transact({ mode, url, token, device, version });
    const result = await pair();
    if (!result.startsWith("pending ")) return result;
    process.stdout.write(result + "\n");
    const limit = setTimeout(() => process.exit(1), 45000);
    if (await line() !== "approved") fail("pairing");
    clearTimeout(limit);
    const final = await pair();
    if (!final.startsWith("paired ")) fail("pairing");
    return final;
  }
  const { url, privateKey, token } = JSON.parse(Buffer.from(await line(), "base64url").toString("utf8"));
  if (!privateKey) fail();
  if (mode === "live" || mode === "live-check") {
    clearTimeout(limit);
    return liveTalk({ url, device: identity(privateKey), token, version, lines, probe: mode === "live-check",
      emit: line => { process.stdout.write(line + "\n"); return process.stdout.writableLength < 512000; } });
  }
  const dialog = mode === "turn" ? await line() : undefined;
  const question = mode === "ask" || mode === "turn" ? await line() : undefined;
  return transact({ mode: mode === "turn" ? "ask" : mode, dialog, url, device: identity(privateKey), token, question, version, cancel: lines.next() });
}

if (process.argv[1] === "legion-voice") {
  const limit = setTimeout(() => process.exit(1), 80000);
  const result = await main(process.argv[2], limit).catch(e => "error " + (allowedErrors.has(e.message) ? e.message : "invalid"));
  clearTimeout(limit);
  await new Promise(resolve => process.stdout.write(result + "\n", resolve));
  process.exit(0);
}
