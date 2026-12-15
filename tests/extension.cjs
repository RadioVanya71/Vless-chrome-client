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
      id:"fixture", onStartup:listen("start"), onInstalled:listen("install"),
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
  const mode=mode=>new Promise(resolve=>events.popup({command:"mode",mode},{id:"fixture"},resolve));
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
