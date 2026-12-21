const {test} = require("node:test");
const assert = require("node:assert/strict");
const vm = require("node:vm");
const fs = require("node:fs");
const path = require("node:path");

function fixture(disk) {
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
  const session = {};
  const sent = [];
  const action = {
    setBadgeText({text}) {this.badge = text;},
    setTitle({title}) {this.title = title;}
  };
  const chrome = {
    action,
    runtime: {
      getManifest:()=>({version:"0.2.28",key:"test-key"}),
      getContexts:async()=>events.contexts || [],
      reload:()=>{events.reloaded=(events.reloaded||0)+1;},
      id:"fixture", getURL:path=>"chrome-extension://fixture/"+path, onStartup:listen("start"), onInstalled:listen("install"),
      onMessage:listen("popup"),
      connectNative(name) {
        assert.equal(name,"com.radiovanya.vless_client");
        return {onMessage:listen("reply"), onDisconnect:listen("end"), postMessage(m) {sent.push(m);}};
      }
    },
    alarms:{onAlarm:listen("alarm"),create(){}},
    storage:{local:{get:async()=>prefs,set:async values=>Object.assign(prefs,values),remove:async k=>delete prefs[k]},
      session:{get:async()=>session,set:async values=>Object.assign(session,values),remove:async k=>delete session[k]}},
    proxy:{settings:proxy},privacy:{network:{webRTCIPHandlingPolicy:rtc}}
  };
  const ctx=vm.createContext({chrome,fetch:async()=>({json:async()=>disk}),setTimeout(fn) {events.poll=fn;},clearTimeout(){}});
  vm.runInContext(fs.readFileSync(path.join(__dirname,"../extension/background.js"),"utf8"),ctx);
  const settle=()=>vm.runInContext("queue",ctx);
  const report=reply=>{events.reply(reply);return settle();};
  const mode=mode=>new Promise(resolve=>events.popup({command:"mode",mode},{id:"fixture",url:chrome.runtime.getURL("popup.html")},resolve));
  return {events,proxy,rtc,mode,report,sent,settle,action};
}
const on = {use_proxy:true,ports:{http:10809,selected:10810,except:10811}};

test("reload only a matching unpacked update while idle and keep old hosts compatible",async()=>{
  const ready={use_proxy:false,released:true,can_reload:true,client_version:"0.2.29"};
  const disk={version:"0.2.29",key:"test-key"};
  const {events,report,sent}=fixture(disk);
  assert.equal("extension_version" in sent[0],false);
  await report(ready);await flush();
  assert.equal(events.reloaded,1);
  events.poll();
  assert.equal(sent.at(-1).extension_version,"0.2.28");
  for (const [file,reply,contexts] of [
    [{...disk,key:"other"},ready], [{...disk,version:"0.2.30"},ready],
    [disk,{...ready,can_reload:false}], [disk,{...ready,...on}],
    [disk,{...ready,client_version:"0.2.28"}], [disk,ready,[{contextType:"POPUP"}]]
  ]) {
    const f=fixture(file);
    f.events.contexts=contexts;
    await f.report(reply);await flush();
    assert.equal(f.events.reloaded,undefined);
  }
  const f=fixture(disk);
  await f.report(on);
  await f.report({...ready,released:false});await flush();
  assert.equal(f.events.reloaded,undefined);
  assert.equal(f.action.badge,"↻");
  assert.equal(f.proxy.value.pacScript.mandatory,true);
});

test("connect, acknowledge, switch modes, disconnect and restore settings", async()=>{
  const {events,proxy,rtc,mode,report,sent}=fixture();
  await report(on);
  assert.equal(proxy.value.rules.singleProxy.port,10809);
  assert.equal(rtc.value,"disable_non_proxied_udp");
  events.poll();
  assert.equal(sent.at(-1).applied_port,10809);
  await report(on); // answer the pending HTTP heartbeat
  await mode("selected");
  assert.equal(sent.at(-1).scope, "selected");
  await report({...on,rules:[]});
  assert.equal(proxy.value.mode, "pac_script");
  events.poll();
  assert.equal(sent.at(-1).applied_port,10810);
  await report({...on,use_proxy:false,released:true});
  assert.equal(proxy.value,proxy.prior);
  assert.equal(rtc.value,rtc.prior);
  await report({...on,rules:[]});
  assert.equal(proxy.value.mode, "pac_script");
  await mode("off");
  await report(on);
  assert.equal(proxy.value,proxy.prior);
});

test("unexpected loss protects the browser until recovery or explicit release", async()=>{
  const {events,proxy,rtc,report,settle}=fixture();
  await report(on);
  await report({error:"offline"});
  assert.equal(proxy.value.pacScript.mandatory,true);
  assert.equal(rtc.value,"disable_non_proxied_udp");
  await report(on);
  events.end();await settle();
  assert.equal(proxy.value.mode,"pac_script");
  events.alarm({name:"reconnect"});await report(on);
  assert.equal(proxy.value.rules.singleProxy.port,10809);
  await report({use_proxy:false,released:true});
  assert.equal(proxy.value,proxy.prior);
  assert.equal(rtc.value,rtc.prior);
});

test("emergency policy keeps direct exceptions, block and first-match precedence", async()=>{
  const {proxy,report,mode}=fixture();
  await report(on); // finish the initial HTTP heartbeat before changing scope
  const rules=[
    {domain:"private.example.test",matching:"Exact",action:"Block",enabled:true},
    {domain:"example.test",matching:"Domain",action:"Direct",enabled:true},
    {domain:"secure.test",matching:"Wildcard",action:"Vpn",enabled:true},
    {domain:"disabled.test",matching:"Domain",action:"Direct",enabled:false}
  ];
  for (const scope of ["except","selected","http"]) {
    await mode(scope);
    await report({...on,rules});
    await report({error:"gone"});
    const pac=vm.runInNewContext(proxy.value.pacScript.data+";FindProxyForURL");
    assert.equal(pac("", "www.example.test.")==="DIRECT",scope!=="http");
    assert.notEqual(pac("", "private.example.test"),"DIRECT");
    assert.notEqual(pac("", "www.secure.test"),"DIRECT");
    assert.equal(pac("", "disabled.test")==="DIRECT",scope==="selected");
    assert.equal(pac("", "notexample.test")==="DIRECT",scope==="selected");
  }
});

test("kill switch can be disabled or released without the native host",async()=>{
  const {events,proxy,report}=fixture();
  await report(on);await report({error:"gone"});
  await new Promise(resolve=>events.popup({command:"release"},sender,resolve));
  assert.equal(proxy.value,proxy.prior);
  await new Promise(resolve=>events.popup({command:"mode",kill:false},sender,resolve));
  await report(on);await report({error:"gone"});
  assert.equal(proxy.value,proxy.prior);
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
    await report(command==="connect"?on:{use_proxy:false,released:true});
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
  assert.match((await old).error, /vless-native-host[.]exe/);
  events.alarm({name:"reconnect"});
  assert.equal(sent.at(-1).command,"sync");
  await report(on);
});

test("switching to selected never defaults to DIRECT before a fresh reply",async()=>{
  const {events,proxy,mode,report,settle}=fixture();
  await report({...on,rules:[]});
  await mode("selected");
  events.end();await settle();
  const pac=vm.runInNewContext(proxy.value.pacScript.data+";FindProxyForURL");
  assert.notEqual(pac("", "private.example.test"),"DIRECT");
});

test("only a verified update shows a badge, confirmation leaves the proxy intact", async()=>{
  const {events,proxy,report,sent,action}=fixture();
  await report(on);
  assert.equal(action.badge,"");
  events.poll();
  await report({...on,update_available:"42.0.0"});
  assert.equal(action.badge,"↑");
  assert.match(action.title,/42\.0\.0/);
  const request = {command:"install_update",version:"42.0.0"};
  const result = new Promise(resolve=>events.popup({command:"panel",request},
    {id:"fixture",url:"chrome-extension://fixture/popup.html"},resolve));
  assert.deepEqual(sent.at(-1),request);
  await report({error:null});
  await result;
  assert.equal(proxy.value.rules.singleProxy.port,10809);
  events.poll();
  await report(on);
  assert.equal(action.badge,"");
  assert.equal(action.title,"Onyx VPN");
});

test("live selected policy sends only matching hosts through VPN and updates without reconnect",async()=>{
  for (const kill of [true,false]) {
    const {events,proxy,mode,report,sent}=fixture();
    const route = () => vm.runInNewContext(proxy.value.pacScript.data+";FindProxyForURL");
    await report(on);
    await new Promise(resolve=>events.popup({command:"mode",kill},sender,resolve));
    await mode("selected");
    await report({...on,rules:[]});
    assert.equal(route()("", "unlisted.test"),"DIRECT");
    const rules=[
      {domain:"public.example.test",matching:"Exact",action:"Direct",enabled:true},
      {domain:"blocked.example.test",matching:"Exact",action:"Block",enabled:true},
      {domain:"example.test",matching:"Domain",action:"Vpn",enabled:true},
      {domain:"single.test",matching:"Exact",action:"Vpn",enabled:true},
      {domain:"disabled.test",matching:"Domain",action:"Vpn",enabled:false}
    ];
    events.poll();
    assert.equal(sent.at(-1).scope,"selected");
    await report({...on,rules});
    assert.equal(proxy.value.pacScript.mandatory,true);
    const pac=route();
    for(const host of ["example.test", "API.EXAMPLE.TEST.", "single.test", "public.example.test"]) {
      assert.equal(pac("",host),"PROXY 127.0.0.1:10810");
    }
    for(const host of ["evilexample.test","disabled.test","cdn.single.test"]) {
      assert.equal(pac("",host),"DIRECT");
    }
    assert.equal(pac("", "blocked.example.test"),"HTTPS 127.0.0.1:1");
    events.poll();
    await report({...on,rules:[]});
    assert.equal(route()("", "example.test"),"DIRECT");
  }
});
