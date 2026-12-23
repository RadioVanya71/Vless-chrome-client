const fs = require("node:fs"), vm = require("node:vm"), assert = require("node:assert/strict");
const test = require("node:test");
const source = fs.readFileSync("NekoBox-Chrome/worker.js","utf8");
const manifest = JSON.parse(fs.readFileSync('NekoBox-Chrome/manifest.json','utf8'));
const getURL = name => 'chrome-extension://test/' + name;
const sender = {id:"test",url:getURL("popup.html")};
const fixture = () => {
  let listener, saved = {};
  function pref(value) {
    const original = {levelOfControl:"controllable_by_this_extension",value};
    return {
      data:original, writes:0,
      async get({incognito}) {assert.equal(incognito,false);return this.data;},
      async set({scope,value}) {
        assert.equal(scope,"regular_only");
        this.writes++;
        this.data = {levelOfControl:"controlled_by_this_extension",value};
      },
      async clear({scope}) {assert.equal(scope,"regular_only"); this.data = original;}
    };
  }
  const proxy=pref({mode:"system"}),rtc=pref("default");
  const chrome = {proxy:{settings:proxy},privacy:{network:{webRTCIPHandlingPolicy:rtc}},
    storage:{local:{get:async()=>saved,set:async obj=>{saved=obj;}}},
    runtime:{getURL,id:"test",onMessage:{addListener:fn=>{listener=fn;}}}};
  vm.runInNewContext(source,{chrome});
  const send = (action,scheme="http",port=2080) => new Promise(resolve=>{
    assert.equal(listener({action,scheme,port},sender,resolve),true);
  });
  return {send,proxy,rtc,listener,chrome};
};
test("packaged files and minimum permissions",()=>{
  assert.deepEqual(manifest.permissions,["proxy","privacy","storage"]);
  assert(!manifest.host_permissions);
  for(const name of [manifest.action.default_popup,manifest.background.service_worker]) assert(fs.existsSync("NekoBox-Chrome/"+name));
});
for(const scheme of ["http","socks5"]) test(scheme+" round trip",async()=>{
  const {send,proxy,rtc}=fixture();
  assert.equal((await send("status")).active,false);
  const a = await send("enable",scheme,12345);
  assert(a.active);
  assert.equal(proxy.data.value.rules.singleProxy.host,"127.0.0.1");
  assert.equal(a.current.scheme,scheme);
  assert.equal(a.current.port,12345);
  assert.equal(rtc.data.value,"disable_non_proxied_udp");
  const b = await send("disable");
  assert.equal(b.last.port,12345);
  assert(!b.active && !b.partial);
  assert.equal(proxy.data.value.mode,"system");
  assert.equal(rtc.data.value,"default");
});
for(const key of ["proxy","rtc"]) for(const level of ["not_controllable","controlled_by_other_extensions"]) test(key+" "+level,async()=>{
  const f=fixture();
  f[key].data={levelOfControl:level};
  assert((await f.send("enable")).error);
  assert.equal(f.proxy.writes+f.rtc.writes,0);
});
test("reject malformed ports and scheme",async()=>{
  const f=fixture();
  for(const port of [0,null,"1080",1023,22.3,65536]) assert((await f.send("enable","http",port)).error);
  assert((await f.send("enable","https")).error);
  assert.equal(f.proxy.writes+f.rtc.writes,0);
});
test("rollback on failure",async()=>{
  const f=fixture();
  f.proxy.set=async()=>{throw new Error("failed")};
  assert.equal((await f.send("enable")).error,"failed");
  assert.equal(f.rtc.data.value,"default");
});
test("reject outside messages",()=>{
  const f=fixture();
  assert.equal(f.listener({action:"enable"},{id:"test",url:"https://example.com"},()=>{}),false);
});
test("serialize operations",async()=>{
  const f=fixture();
  const [a,b,c]=await Promise.all([f.send("enable"),f.send("enable"),f.send("disable")]);
  assert(a.active && b.error && !c.active);
});
test("popup with simulated Chrome",async()=>{
  const {chrome,send}=fixture();
  const ui={}; const get = id=>ui[id]??={value:"",textContent:"",addEventListener(e,cb){this[e]=cb;},focus(){}};
  get("scheme").value="socks5";
  chrome.runtime.sendMessage=({action,scheme,port}) => send(action,scheme,port);
  const flush=()=>new Promise(resolve=>setImmediate(resolve));
  vm.runInNewContext(fs.readFileSync("NekoBox-Chrome/popup.js","utf8"),{chrome,document:{getElementById:get,querySelector:get}});
  await flush();
  assert(!get("port").disabled);
  get("port").value="2080";
  get("form").submit({preventDefault(){}});
  await flush();
  assert(!get("apply").disabled && get("port").disabled && get("info").textContent.includes("127.0.0.1:2080"));
  get("form").submit({preventDefault(){}});
  await flush();
  assert(!get("port").disabled && !get("apply").disabled);
});
