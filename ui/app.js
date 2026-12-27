const host = window.chrome.webview;
const pending = new Map(), listeners = new Map();
let sequence = 0;

function invoke(method, params = {}) {
  return new Promise((resolve, reject) => {
    const id = ++sequence;
    const nativeDialog = ["ui.chooseFolder", "ui.chooseCodexFile"].includes(method);
    const timer = setTimeout(() => {
      pending.delete(id);
      reject(new Error("操作超时，请重试。"));
    }, nativeDialog ? 600000 : 12000);
    pending.set(id, {resolve, reject, timer});
    host.postMessage(JSON.stringify({v:1, type:"request", id, method, params}));
  });
}
function on(name, fn) {
  if (!listeners.has(name)) listeners.set(name, new Set());
  listeners.get(name).add(fn);
  return () => listeners.get(name).delete(fn);
}
host.addEventListener("message", ({data:m}) => {
  if (m.v !== 1) return;
  if (m.type === "event") {
    listeners.get(m.event)?.forEach(fn => fn(m.data));
  } else if (m.type === "response") {
    const request = pending.get(m.id);
    if (!request) return;
    clearTimeout(request.timer);
    pending.delete(m.id);
    if (m.error) request.reject(new Error(m.error.message));
    else request.resolve(m.result);
  }
});
window.codexUsage = Object.freeze({invoke, on});

const $ = id => document.getElementById(id);
const iconPaths = {
  gauge:"M3 18a10 10 0 1 1 18 0H3ZM12 14l5-6M6 12h.5M12 6v1M18 12h.5",
  bars:"M4 4v16h17M8 15v-3m5 3V6m5 9V9",
  minimize:"M5 12h14",
  maximize:"M5 5h14v14H5z",
  restore:"M8 8V4h12v12h-4M4 8h12v12H4z",
  moon:"M20.5 14A9 9 0 0 1 10 3.5 9 9 0 1 0 20.5 14Z",
  sun:"M17 12a5 5 0 1 1-10 0 5 5 0 0 1 10 0M12 2v2m0 16v2M2 12h2m16 0h2M5 5l1.5 1.5m11 11L19 19M5 19l1.5-1.5m11-11L19 5",
  chevron:"m6 9 6 6 6-6",
  check:"m5 12 4 4L19 6",
  settings:"M9 4 10 2h4l1 2 2 1 2-.3 2 3.5-1.4 1.7v4.2l1.4 1.7-2 3.5-2-.3-2 1-1 2h-4l-1-2-2-1-2 .3-2-3.5 1.4-1.7V9.9L3 8.2l2-3.5L7 5zM16 12a4 4 0 1 1-8 0 4 4 0 0 1 8 0",
  close:"m6 6 12 12M6 18 18 6",
  refresh:"M20 4v6h-6M4 20v-6h6M4 9a8.4 8.4 0 0 1 14-3l2 4M4 14l2 4a8.4 8.4 0 0 0 14-3",
  info:"M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0M12 11v5m0-9v.5",
  clock:"M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0M12 6v6l4 2",
  token:"m12 2 9 5v10l-9 5-9-5V7zM3 7l9 5 9-5m-9 5v10",
  list:"M8 5h13M8 12h13M8 19h13M3 5h.5M3 12h.5M3 19h.5",
  cache:"M3 6c0-5 18-5 18 0S3 11 3 6v12c0 5 18 5 18 0V6M3 12c0 5 18 5 18 0",
  layers:"m12 3 10 5-10 5L2 8zM2 12l10 5 10-5M2 16l10 5 10-5"
};
function el(tag, cls, text) {
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  if (text != null) node.textContent = text;
  return node;
}
function svg(tag, attrs) {
  const node = document.createElementNS("http://www.w3.org/2000/svg",tag);
  for (const [k,v] of Object.entries(attrs)) node.setAttribute(k, v);
  return node;
}
function icon(key) {
  const node = svg("svg",{viewBox:"0 0 24 24",class:"icon",fill:"none",stroke:"currentColor",
    "stroke-width":1.8,"stroke-linecap":"round","stroke-linejoin":"round","aria-hidden":"true"});
  node.append(svg("path",{d:iconPaths[key]}));
  return node;
}
document.querySelectorAll("[data-icon]").forEach(node => node.prepend(icon(node.dataset.icon)));

let settings, timer, latestReport, local = false, renderId = 0, changed = 0;
let filter = {days:7,model:null};
const darkMode = matchMedia("(prefers-color-scheme:dark)");
const fmt = n => n == null ? "—" : n.toLocaleString("en-US", {maximumFractionDigits:2});
function compact(n) {
  if (n == null || n < 1e4) return fmt(n);
  // Promote a rounded 10,000 万 to 1 亿.
  const units = ["万","亿","万亿"];
  let i=0, scaled=n/1e4;
  while (i<units.length-1 && Math.round(scaled*100)>=1e6) {
    scaled/=1e4;
    i++;
  }
  return scaled.toLocaleString("zh-CN",{maximumFractionDigits:2,useGrouping:false})+units[i];
}
const pad = n => String(n).padStart(2,"0");
function time(value, day=false, seconds=false) {
  if (!value) return "—";
  const d = new Date(value);
  const prefix = day ? pad(d.getMonth()+1)+"/"+pad(d.getDate())+" " : "";
  return prefix+pad(d.getHours())+":"+pad(d.getMinutes())+(seconds ? ":"+pad(d.getSeconds()) : "");
}
function toast(message) {
  if ($("preferences").open) {
    $("preferencesError").textContent = message;
    $("preferencesError").hidden = false;
    return;
  }
  clearTimeout(timer);
  $("toast").textContent = message;
  $("toast").hidden = false;
  timer = setTimeout(() => $("toast").hidden = true,3500);
}
function guarded(fn) {
  return async (...args) => {
    try { await fn(...args); }
    catch (e) { toast(e.message); }
  };
}
function press(id, fn) { $(id).addEventListener("click",guarded(fn)); }

// Retain keyboard focus on the combobox while navigating the model list.
function picker(id, name, change) {
  const root=$(id+"Picker"), button=el("button"), list=el("div");
  button.id=id;
  button.setAttribute("role","combobox");
  button.setAttribute("aria-expanded","false");
  button.setAttribute("aria-haspopup","listbox");
  list.id=id+"Options";
  list.hidden=true;
  list.setAttribute("role","listbox");
  list.setAttribute("aria-label",name);
  button.setAttribute("aria-controls",list.id);
  root.append(button,list);
  let items=[], selected=0, active=0;
  function close() {
    list.hidden=true;
    button.setAttribute("aria-expanded","false");
    button.removeAttribute("aria-activedescendant");
  }
  function highlight(index) {
    list.children[active]?.classList.remove("active");
    active=Math.max(0,Math.min(index,items.length-1));
    const row=list.children[active];
    row.classList.add("active");
    button.setAttribute("aria-activedescendant",row.id);
    row.scrollIntoView({block:"nearest"});
  }
  function open() {
    if(!items.length) return;
    list.hidden=false;
    button.setAttribute("aria-expanded","true");
    highlight(selected);
  }
  function set(value, choices=items) {
    if (items.length===choices.length && items[selected]?.[0]===value &&
        choices.every(([v],i)=>items[i][0]===v)) return;
    close();
    items=choices;
    selected=Math.max(0,items.findIndex(([v])=>v===value));
    const [,label]=items[selected];
    button.title=label;
    button.setAttribute("aria-label",name+"，"+label);
    button.replaceChildren(icon("layers"),el("span","",label),icon("chevron"));
    list.replaceChildren(...items.map(([,text],i)=>{
      const row=el("div");
      row.id=id+"Option"+i;
      row.title=text;
      row.setAttribute("role","option");
      row.setAttribute("aria-selected",i===selected);
      row.append(el("span","",text),icon("check"));
      row.addEventListener("click",()=>choose(i));
      return row;
    }));
  }
  const choose=guarded(async i=>{
    close();
    button.focus({preventScroll:true});
    if(i!==selected) await change(items[i][0]);
  });
  button.addEventListener("click",()=>list.hidden?open():close());
  button.addEventListener("keydown",e=>{
    if (e.key==="Escape" && !list.hidden) close();
    else if (["ArrowDown","ArrowUp","Home","End"].includes(e.key)) {
      if (list.hidden) open();
      else highlight(e.key==="Home"?0:e.key==="End"?items.length-1:active+(e.key==="ArrowDown"?1:-1));
    } else if ((e.key==="Enter" || e.key===" ") && !list.hidden) choose(active);
    else return;
    e.preventDefault();
    e.stopPropagation();
  });
  list.addEventListener("mousedown",e=>e.preventDefault());
  button.addEventListener("blur",close);
  document.addEventListener("pointerdown",e=>{if(!root.contains(e.target)) close();});
  return {set,close};
}
const modelPicker=picker("model","模型",value=>{
  filter.model=value;
  return render();
});

function duration(minutes) {
  if (!minutes) return "周期未知";
  if (minutes % 1440 === 0) return minutes/1440+" 天";
  if (minutes % 60 === 0) return minutes/60+" 小时";
  return minutes+" 分钟";
}
function until(value) {
  if (!value) return "重置时间未知";
  const minutes = Math.ceil((Date.parse(value)-Date.now())/60000);
  if (minutes <= 0) return "已到重置时间，请刷新";
  const d = Math.floor(minutes/1440), h = Math.floor(minutes%1440/60);
  return "还有 "+(d ? d+" 天 "+h+" 小时" : (h?h+" 小时 ":"")+minutes%60+" 分钟");
}
function ring(value) {
  const g = el("div","gauge"+(value!=null && value<=10?" low":""));
  const drawing = svg("svg",{viewBox:"0 0 160 160","aria-hidden":"true"});
  const circle = {cx:80,cy:80,r:71,"stroke-width":12,"stroke-linecap":"round",fill:"none",pathLength:100};
  drawing.append(svg("circle",{...circle,class:"track"}));
  if (value>0) drawing.append(svg("circle",{...circle,class:"arc","stroke-dasharray":value+" 100"}));
  const center = el("div","center"), number = el("strong","",fmt(value));
  if (value!=null) number.append(el("span","","%"));
  center.append(number,el("small","","剩余额度"));
  g.append(drawing,center);
  return g;
}
function pair(label,value,hint) {
  const line=el("div","between");
  line.append(el("small","",label),el("strong","",value));
  if (hint) line.title=hint;
  return line;
}
function quotaPanel(o) {
  const q=o.quota;
  const nodes=[];
  if (q) q.pools.forEach((pool,i)=>pool.windows.forEach((w,j)=>{
    const card=el("article","card pool"), info=el("div","window");
    const chips=el("div","chips");
    chips.append(el("span","chip",pool.name || (pool.id==="codex" ? "Codex" : pool.id)));
    if (q.plan) chips.append(el("span","chip gray",({prolite:"Pro Lite",plus:"Plus",pro:"Pro",free:"Free"})[q.plan] || q.plan));
    if (o.source==="snapshot") chips.append(el("span","chip warn","日志快照"));
    const stamp=el("div","stamp");
    stamp.append(icon("clock"),el("span","","重置时间  "+time(w.resetsAt,true)));
    info.append(chips,el("h2","",duration(w.minutes)+"额度"),stamp,el("p","meta",until(w.resetsAt)));
    const stats=el("div","details"), d=o.details[i]?.[j];
    const tokens=(label,n)=>pair(label,compact(n),n==null?"日志未覆盖完整窗口。":fmt(n)+" Tokens");
    stats.append(tokens("本期本机 Tokens",d?.current),tokens("上期本机 Tokens",d?.previous),
      pair("可用重置次数",q.resetCount==null?"—":fmt(q.resetCount)+" 次","由账户服务返回，本版本仅供查看。"));
    card.append(ring(w.remaining),info,stats);
    nodes.push(card);
  }));
  if (!nodes.length) {
    const panel=el("article","card placeholder");
    const loading=o.source==="loading";
    panel.append(icon(loading?"refresh":"gauge"),el("h2","",loading?"正在读取账户额度…":"暂无可用额度数据"),
      el("p","meta",loading?"正在连接本机 Codex CLI":"本机用量统计仍可使用"));
    nodes.push(panel);
  }
  $("quota").replaceChildren(...nodes);
}
function metric(key,title,value,full) {
  const box=el("div","metric"), label=el("div","label");
  label.append(icon(key),el("span","",title));
  box.append(label,el("strong","",value));
  if(full) box.title=full;
  return box;
}
function drawChart(r) {
  const chart=$("chart"), tip=$("tooltip");
  tip.hidden=true;
  const width=Math.round(chart.getBoundingClientRect().width);
  if (!width || !r) return;
  chart.setAttribute("viewBox","0 0 "+width+" 154");
  const bins=r.bins;
  const max=Math.max(...bins);
  const unit=Math.pow(10,Math.floor(Math.log10(max || 1))-1);
  const top=max ? Math.ceil(max/(3*unit))*unit*3 : 3;
  const left=76, step=(width-left-5)/bins.length, bar=Math.min(step*.58,40);
  const children=[];
  const label=(x,y,txt,anchor="middle")=>{
    const t=svg("text",{x,y,"text-anchor":anchor});
    t.textContent=txt;
    children.push(t);
  };
  for(let i=0;i<=3;i++) {
    const y=10+i*37;
    children.push(svg("line",{x1:left,y1:y,x2:width-1,y2:y,"stroke-dasharray":i<3?"4 4":"0"}));
    label(left-10,y+4,compact(top*(3-i)/3),"end");
  }
  bins.forEach((n,i)=>{
    const x=left+step*(i+.5), h=n ? Math.max(n/top*111,3):2;
    const d=new Date(r.at || Date.now());
    d.setDate(d.getDate()+1+i-bins.length);
    const date=r.days===1?pad(i)+":00":pad(d.getMonth()+1)+"/"+pad(d.getDate());
    const text=date+"　"+compact(n)+" Tokens"+(n>=1e4?"（"+fmt(n)+"）":"");
    const rect=svg("rect",{x:x-bar/2,y:121-h,width:bar,height:h,rx:Math.min(4,h/3),
      class:n?"bar-value":"zero",tabindex:n?0:-1,"aria-label":text});
    const show=()=>{tip.textContent=text;tip.hidden=false;};
    rect.addEventListener("pointerenter",show);
    rect.addEventListener("focus",show);
    rect.addEventListener("pointerleave",()=>tip.hidden=true);
    rect.addEventListener("blur",()=>tip.hidden=true);
    children.push(rect);
    const stride=r.days===7?1:r.days===1?(width<560?6:3):(width<560?7:5);
    if (i===bins.length-1 || (i%stride===0 && bins.length-1-i>=stride*.7)) {
      label(Math.max(left+14,Math.min(width-20,x)),145, date);
    }
  });
  if (!max) label(width/2,63,r.at?"所选范围暂无用量记录":"正在读取本机用量…");
  chart.replaceChildren(...children);
}
new ResizeObserver(()=>drawChart(latestReport)).observe($("chart"));
function report(r) {
  latestReport=r;
  const t=r.totals, cache=t.input ? fmt(100*t.cached/t.input)+"%" : "—";
  const unavailable=!r.at || r.missingHome || (!r.count && r.unreadable);
  $("metrics").replaceChildren(
    metric("token","总 Tokens",unavailable?"—":compact(t.total),unavailable?null:fmt(t.total)+" Tokens"),
    metric("list","用量记录",unavailable?"—":compact(r.count),unavailable?null:fmt(r.count)+" 条"),
    metric("cache","缓存占比",cache,fmt(t.cached)+" 缓存输入 / "+fmt(t.input)+" 输入"),
    metric("layers","使用模型",unavailable?"—":fmt(filter.model && local ? Number(r.count>0) : r.models.length)));
  drawChart(r);
  const info=[];
  if(r.missingHome) info.push("找不到 Codex 数据目录");
  if(r.unreadable) info.push(r.unreadable+" 个路径不可读");
  if(r.bad) info.push("跳过 "+r.bad+" 条异常记录");
  if(r.partial) info.push(r.partial+" 个文件末行尚未写完");
  $("quality").hidden=!info.length;
  $("quality").textContent=info.join(" · ");
  if(!local) return;
  const names=new Set(r.models);
  if(filter.model) names.add(filter.model);
  modelPicker.set(filter.model,[[null,"全部模型"],...[...names].map(m=>[m,m])]);
  $("rows").replaceChildren(...r.recent.map(row=>{
    const tr=el("tr");
    for(const v of [time(row.at,true),row.model,row.input,row.cached,row.output,row.total]) {
      const number=typeof v==="number";
      const td=el("td","",number?compact(v):v);
      td.title=number?fmt(v):v;
      tr.append(td);
    }
    return tr;
  }));
  $("empty").hidden=!!r.count;
}
async function render() {
  const id=++renderId;
  const [o,r]=await Promise.all([invoke("overview"),local?invoke("getLocalUsage",filter):null]);
  if(id!==renderId) return;
  const refresh=$("refresh");
  refresh.disabled=o.busy;
  refresh.classList.toggle("busy",o.busy);
  for (const key of ["folder","file","reset"]) $(key).disabled=o.busy;
  const status=$("status");
  status.className=local?"":o.source;
  const liveTime=time(o.quota?.at,o.source==="snapshot",true);
  status.textContent=local ? (r.at?"更新于 "+time(r.at,false,true):"正在索引…") :
    ({live:"实时 · "+liveTime,snapshot:"快照 · "+liveTime,loading:"正在连接…",unknown:"未同步"})[o.source];
  const notice=local ? "" : (o.error || (o.low?"部分窗口剩余额度已降至 10% 或以下。":""));
  $("notice").textContent=notice;
  $("notice").hidden=!notice;
  $("period").textContent=local ? (filter.days===1?"今天":"近 "+filter.days+" 天")+"用量" : "近 30 天本机用量";
  if(!local) quotaPanel(o);
  report(r || o.usage);
  $("note").textContent=local ?
    "仅统计本机已记录的用量。缓存输入已计入输入，推理已计入输出。按本地时区显示最近 8 条记录。" :
    "额度来自 Codex，Tokens 仅统计本机日志。窗口记录覆盖不足时显示“—”。";
}
function page(toLocal) {
  modelPicker.close();
  local=toLocal;
  $(local?"local":"account").setAttribute("aria-current","page");
  $(local?"account":"local").removeAttribute("aria-current");
  $("heading").textContent=local?"本机用量":"账户额度";
  $("quota").hidden=$("details").hidden=local;
  $("filters").hidden=$("records").hidden=!local;
  return render();
}
function setIconButton(id,key,title) {
  const button=$(id);
  if(button.dataset.icon!==key) {
    button.dataset.icon=key;
    button.replaceChildren(icon(key));
  }
  button.title=title;
  button.setAttribute("aria-label",title);
}
function setTray(available) {
  setIconButton("closeWindow","close",available?"关闭到托盘":"最小化到任务栏");
  $("closeHint").textContent=available?"关闭窗口后程序留在托盘。可从托盘菜单或这里退出。":"托盘不可用，关闭窗口会最小化到任务栏。";
}
function applyTheme() {
  const theme=settings.settings.theme;
  const dark=theme==="dark" || (theme==="system" && darkMode.matches);
  document.documentElement.classList.toggle("dark",dark);
  setIconButton("themeToggle",dark?"sun":"moon",(dark?"切换到浅色":"切换到深色")+"，右键跟随系统");
  host.postMessage(dark?"window:dark":"window:light");
}
function configure(config) {
  if (!config) return;
  settings=config;
  setTray(config.tray);
  $("auto").checked=config.settings.autoRefresh;
  $("home").textContent=config.home || "未检测到";
  $("cli").textContent=config.cli || "未检测到";
  $("cliTitle").textContent="Codex CLI"+(config.cliVersion?" · "+config.cliVersion:"");
  $("version").textContent="CodexUsage  "+config.version;
  $("preferencesError").hidden=!config.corrupt;
  $("preferencesError").textContent=config.corrupt?"无法读取设置，当前使用默认值。":"";
  applyTheme();
}
press("account",()=>page(false));
press("local",()=>page(true));
press("details",()=>{setDays(30);filter.model=null;return page(true);});
press("refresh",()=>invoke("refresh"));
for (const [id,cmd] of Object.entries({minimize:"minimize",maximize:"maximize",closeWindow:"close",quit:"quit"})) {
  press(id,()=>host.postMessage("window:"+cmd));
}
let nativeDrag=true;
on("frame",state=>{
  nativeDrag=state.nativeDrag;
  setIconButton("maximize",state.maximized?"restore":"maximize",state.maximized?"还原":"最大化");
});
document.querySelector("header").addEventListener("mousedown",e=>{
  if (!nativeDrag && e.button===0 && !e.target.closest("button")) {
    host.postMessage(e.detail===2?"window:maximize":"window:drag");
  }
});
async function savePreferences(theme,autoRefresh) {
  try { configure(await invoke("updateSettings",{theme,autoRefresh})); }
  catch(e){configure(settings);throw e;}
}
async function toggleTheme() {
  const theme=document.documentElement.classList.contains("dark")?"light":"dark";
  await savePreferences(theme,settings.settings.autoRefresh);
}
press("themeToggle",toggleTheme);
$("themeToggle").addEventListener("contextmenu",guarded(async e=>{
  e.preventDefault();
  await savePreferences("system",settings.settings.autoRefresh);
  toast("主题已跟随系统");
}));
async function openSettings() {
  configure(await invoke("bootstrap"));
  $("preferences").showModal();
}
press("settings",openSettings);
press("close",()=>$("preferences").close());
press("folder",async()=>configure(await invoke("ui.chooseFolder")));
press("file",async()=>configure(await invoke("ui.chooseCodexFile")));
press("reset",async()=>configure(await invoke("resetPaths")));
darkMode.addEventListener("change",()=>{if(settings)applyTheme();});
$("auto").addEventListener("change",guarded(()=>savePreferences(settings.settings.theme,$("auto").checked)));
function setDays(days) {
  filter.days=days;
  document.querySelectorAll("[data-days]").forEach(b=>b.setAttribute("aria-pressed", Number(b.dataset.days)===days));
}
document.querySelectorAll("[data-days]").forEach(b=>b.addEventListener("click",guarded(()=>{
  setDays(Number(b.dataset.days));
  filter.model=null;
  return render();
})));
on("changed",guarded(async({busy})=>{
  changed++;
  await render();
  if(!busy && $("preferences").open) configure(await invoke("bootstrap"));
}));
on("refresh",guarded(()=>invoke("refresh")));
on("tray",setTray);
on("busy",()=>toast("操作过于频繁，请稍后重试。"));
on("error",toast);

async function smokeTest() {
  try {
    for (const [n,expected] of [[null,"—"],[0,"0"],[9999,"9,999"],[10000,"1万"],[123456,"12.35万"],
      [99999999,"1亿"],[1e8,"1亿"],[266400000,"2.66亿"],[1e12,"1万亿"]]) {
      if(compact(n)!==expected) throw new Error("用量单位错误");
    }
    const before=document.documentElement.classList.contains("dark");
    await toggleTheme();
    if(document.documentElement.classList.contains("dark")===before) throw new Error("切换主题失败");
    $("themeToggle").dispatchEvent(new MouseEvent("contextmenu",{cancelable:true}));
    await openSettings();
    if(settings.settings.theme!=="system" || !$("preferences").open ||
       $("preferences").querySelector("select,[role=combobox]") ||
       document.querySelectorAll("header button").length!==7) throw new Error("设置或顶栏异常");
    $("close").click();
    for(let i=0;i<100;i++) {
      const reply=await invoke("hello");
      if (!reply.smoke) throw new Error();
    }
    const rejected=await invoke("unknown").then(()=>false,()=>true);
    const o=await invoke("overview");
    if(!changed || !rejected || o.busy || o.quota.pools[0].windows[0].remaining!==67) throw new Error();
    await page(true);
    if($("rows").children.length!==1 || !$("chart").querySelector("rect.bar-value")) throw new Error();
    $("model").click();
    if($("modelOptions").hidden || $("modelOptions").childElementCount!==2) throw new Error();
    $("modelOptions").lastElementChild.click();
    if(filter.model!=="test" || !$("modelOptions").hidden) throw new Error();
    await page(false);
    if(!$("quota").textContent.includes("67%")) throw new Error();
    void invoke("testResult",true);
  } catch { void invoke("testResult",false); }
}
try {
  const hello=await invoke("hello");
  configure(await invoke("bootstrap"));
  await invoke("refresh");
  await render();
  if(hello.smoke) await smokeTest();
} catch (e) {
  $("status").textContent="连接失败";
  $("notice").textContent=e.message;
  $("notice").hidden=false;
}
