const {test} = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const fs = require("node:fs");
const path = require("node:path");

function fixture() {
  const events = {};
  const listen = name => ({addListener(callback) {events[name] = callback;}});
  function setting(value) {
    return {
      prior: value, value, owned: false, blocked: false,
      async get() {
        return {value:this.value,levelOfControl:this.blocked ? "controlled_by_other_extensions" :
          this.owned ? "controlled_by_this_extension" : "controllable_by_this_extension"};
      },
      async set({scope, value}) {
        assert.equal(scope, "regular_only");
        this.owned = true;
        this.value = value;
      },
      async clear({scope}) {
        assert.equal(scope, "regular_only");
        this.owned = false;
        this.value = this.prior;
      }
    };
  }
  const proxy = setting({mode:"system"});
  const rtc = setting("default");
  const prefs = {};
  const sent = [];
  const chrome = {
    runtime: {
      id:"fixture", getURL:path=>"chrome-extension://fixture/"+path, onStartup:listen("start"), onInstalled:listen("install"),
      onMessage:listen("popup"),
      connectNative(name) {
        assert.equal(name,"com.radiovanya.vless_client");
        return {onMessage:listen("reply"), onDisconnect:listen("end"), postMessage(m) {sent.push(m);}};
      }
    },
    alarms:{onAlarm:listen("alarm"),create(){}},
    storage:{local:{get:async()=>prefs,set:async values=>Object.assign(prefs,values)}},
    proxy:{settings:proxy},privacy:{network:{webRTCIPHandlingPolicy:rtc}}
  };
  const ctx=vm.createContext({chrome,setTimeout(fn) {events.poll=fn;},clearTimeout(){}});
  vm.runInContext(fs.readFileSync(path.join(__dirname,"../extension/background.js"),"utf8"),ctx);
  const settle=()=>vm.runInContext("queue",ctx);
  const report=reply=>{events.reply(reply);return settle();};
  const mode=mode=>new Promise(resolve=>events.popup({command:"mode",mode},{id:"fixture",url:chrome.runtime.getURL("popup.html")},resolve));
  return {events,proxy,rtc,mode,report,sent,settle};
}
const on = {use_proxy:true,ports:{http:10809,selected:10810,except:10811}};

test("connect, acknowledge, switch modes, disconnect and restore settings", async()=>{
  const {events,proxy,rtc,mode,report,sent}=fixture();
  await report(on);
  assert.equal(proxy.value.rules.singleProxy.port,10809);
  assert.equal(rtc.value,"disable_non_proxied_udp");
  events.poll();
  assert.equal(sent.at(-1).applied_port,10809);
  await mode("selected");
  assert.equal(proxy.value.rules.singleProxy.port,10810);
  await report({...on,use_proxy:false});
  assert.equal(proxy.value,proxy.prior);
  assert.equal(rtc.value,rtc.prior);
  await report(on);
  assert.equal(proxy.value.rules.singleProxy.port,10810);
  await mode("off");
  await report(on);
  assert.equal(proxy.value,proxy.prior);
});

test("exit or loss of the native connection releases the proxy and WebRTC", async()=>{
  const {events,proxy,rtc,report,settle}=fixture();
  await report(on);
  await report({error:"offline"});
  assert.equal(proxy.value,proxy.prior);
  assert.equal(rtc.value,rtc.prior);
  await report(on);
  events.end();await settle();
  assert.equal(proxy.value,proxy.prior);
  assert.equal(rtc.value,rtc.prior);
  events.alarm({name:"reconnect"});await report(on);
  assert.equal(proxy.value.rules.singleProxy.port,10809);
});

test("invalid port or another extension controlling the proxy cannot report success",async()=>{
  const {proxy,rtc,report,mode}=fixture();
  await report({...on,ports:{http:1}});
  assert.equal(proxy.owned,false);
  proxy.blocked=true;
  await report(on);
  const state=await mode("http");
  assert.equal(state.active,false);
  assert.ok(state.problem);
  assert.equal(rtc.owned,false);
  assert.equal(proxy.owned,false);
});

const sender = {id:"fixture",url:"chrome-extension://fixture/popup.html"};
const popup = (events, request) => new Promise(resolve => {
  assert.equal(events.popup({command:"panel",request},sender,resolve),true);
});
const flush = () => new Promise(resolve=>setImmediate(resolve));

test("popup and heartbeat replies stay paired without clearing an active proxy",async()=>{
  const {events,proxy,report,sent}=fixture();
  const panel=popup(events,{command:"dashboard"});
  const action=popup(events,{command:"check_all"});
  assert.deepEqual(sent.map(s=>s.command),["sync","dashboard","check_all"]);
  await report(on);
  await report({use_proxy:false,dashboard:{connected:true}});
  await report({use_proxy:false,error:null});
  const result=await panel;
  assert.equal(result.reply.dashboard.connected,true);
  assert.equal((await action).reply.error,null);
  assert.equal(proxy.value.rules.singleProxy.port,10809);
  events.poll();
  assert.equal(sent.at(-1).applied_port,10809);
});

test("popup actions synchronize Chrome immediately and restore the old settings",async()=>{
  const {events,proxy,rtc,report,sent}=fixture();
  await report({use_proxy:false});
  for (const command of ["connect","disconnect"]) {
    const response=popup(events,{command});
    assert.equal(sent.at(-1).command,command);
    await report({error:null,use_proxy:false});
    await flush();
    assert.equal(sent.at(-1).command,"sync");
    await report(command==="connect"?on:{use_proxy:false});
    assert.equal((await response).active,command==="connect");
  }
  assert.equal(proxy.value,proxy.prior);
  assert.equal(rtc.value,rtc.prior);
});

test("startup is opt-in and never triggered by polling",async()=>{
  const {events,report,sent}=fixture();
  await report({use_proxy:false});
  await events.start();
  assert.deepEqual(sent.map(s=>s.command),["sync"]);
  await new Promise(resolve=>events.popup({command:"mode",autostart:true},sender,resolve));
  const starting=events.start();
  await flush();
  assert.equal(sent.at(-1).command,"dashboard");
  await report({dashboard:{main:true,ready:true,desired:false}});
  await flush();
  assert.equal(sent.at(-1).command,"connect");
  await report({error:null});
  await flush();
  assert.equal(sent.at(-1).command,"sync");
  await report(on);
  await starting;
});

test("reject commands outside the popup, unknown operations and stale port requests",async()=>{
  const {events,report,sent}=fixture();
  await report({use_proxy:false});
  const message={command:"panel",request:{command:"connect"}};
  for (const from of [{...sender,id:"foreign"},{...sender,url:"https://example.test/"}]) {
    assert.equal(events.popup(message,from,()=>assert.fail()),undefined);
  }
  assert.ok((await popup(events,{command:"sync",applied_port:10809})).error);
  assert.equal(sent.length,1);
  const old=popup(events,{command:"dashboard"});
  events.end();
  assert.ok((await old).error);
  events.alarm({name:"reconnect"});
  assert.equal(sent.at(-1).command,"sync");
  await report(on);
});
