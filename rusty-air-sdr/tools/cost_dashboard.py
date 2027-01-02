# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Kristijonas Adomaitis and OnAir contributors
"""Build a local, offline browser for the function cost register."""
from argparse import ArgumentParser
from pathlib import Path
import csv
import json

PAGE = """<!doctype html>
<html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>RustyAirSDR | Function costs</title>
<style>
*{box-sizing:border-box}body{color:#193444;background:#f4f7f7;font:15px/1.5 system-ui;margin:0}
main{max-width:1180px;margin:auto;padding:3vw}header{display:flex;align-items:center;gap:10px;font-weight:700;letter-spacing:1px}
svg{width:45px;height:29px}h1{margin:24px 0 0;letter-spacing:-1.4px;font-size:clamp(27px,4vw,41px)}
p{max-width:84ch;margin:6px 0 20px;color:#465f6a}
nav,section,footer{display:flex;gap:10px;flex-wrap:wrap;align-items:center}
button,select,input{color:inherit;padding:10px 13px;border:1px solid #bccdcd;border-radius:8px;background:white;font:inherit}
button,select{cursor:pointer}button:disabled{cursor:default;opacity:.55}
nav button{flex:1;text-align:left;white-space:nowrap;min-width:124px}
button[aria-pressed=true]{color:white;background:#075b59;border-color:#075b59}
button strong{display:block;font-size:23px}section{margin-top:20px}section>*{flex:1;min-width:0}
input{flex:2}footer{margin:14px 0}output{margin-right:auto;font-variant-numeric:tabular-nums}
article{border:1px solid #d5dfe1;background:white;border-radius:10px;overflow:hidden}
.row{display:grid;grid-template-columns:39% 22% 22% 17%;padding:13px 16px;overflow-wrap:anywhere}
.row+.row{border-top:1px solid #e0e9e9}.row>*{padding-right:10px}
.head{background:#e6eeee;font-weight:600}small{display:block;font:12px/1.5 system-ui;color:#526e7c;margin-top:4px}
code{font-size:14px;color:#075b59}b{font-size:14px}label{display:none}
dialog{border:1px solid #bccdcd;border-radius:12px;width:min(95vw,920px);color:inherit;background:white}
dialog::backdrop{background:#10283399}dialog pre{white-space:pre-wrap;overflow-wrap:anywhere;font:14px/1.6 monospace}
dialog header{justify-content:space-between}button.doc{font-size:12px;display:block;padding:4px 7px;color:#075b59;margin-top:5px;overflow-wrap:anywhere;max-width:100%}
@media(max-width:660px){main{padding:18px 14px}section>*{flex:1 0 100%}nav button{flex-basis:44%}
.head{display:none}.row{grid-template-columns:1fr 1fr;gap:9px}.row>*:first-child,.row>*:last-child{grid-column:span 2}
label{display:block;font:13px system-ui;color:#526e7c}footer{gap:6px}output{width:100%}}
</style>
<main><header><svg viewBox="0 0 45 29" aria-hidden="true"><path d="M0 16H9L13 6L18 26L24 2L29 21L33 12L36 16H45" stroke="#08766e" stroke-width="3" fill="none"/></svg>RustyAirSDR</header>
<h1>Function costs</h1>
<p>Search production candidates by function or file. Reviewed estimates use the input dimensions in the named review. Open entries still need analysis. Declarations and tests are excluded.</p>
<div style="display:flex;gap:10px;margin-bottom:18px;flex-wrap:wrap">
<button id="timings">Lag measurements</button><button id="scores">Weighted decisions</button></div>
<nav aria-label="Review status"></nav>
<section><input id="query" aria-label="Search functions and paths" placeholder="Search function or path">
<select id="pkg" aria-label="Package"><option value="">All packages</option></select>
<select id="order" aria-label="Sort"><option>Source order</option><option>Longest bodies first</option><option>Function name</option></select></section>
<footer><output aria-live="polite"></output><button id="prev">Previous</button><button id="next">Next</button></footer>
<article><div class="row head"><span>Function and source</span><span>Time · Big O</span><span>Peak memory · Big M</span><span>Review</span></div>
<div id="list"></div></article>
<p>Primitive rules assume ordinary built-in types and operations. Body length counts source lines and cannot predict runtime. See docs/complexity/function-audit.md for the method.</p></main>
<dialog aria-labelledby="docname"><header><span id="docname"></span><form method="dialog"><button>Close</button></form></header><pre></pre></dialog>
<script>
const docs=DOC_DATA;
const rows=DATA_ROWS, $=s=>document.querySelector(s), pkg=$('#pkg'), order=$('#order'), query=$('#query');
const names=['All bodies','Reviewed','Primitive rules','Open'], fmt=n=>n.toLocaleString('en-US');
const packageOf=r=>r[0].split('/src/')[0], packages=new Set(), size=50;
for(const row of rows)packages.add(packageOf(row));
for(const path of packages)pkg.add(new Option(path.replace('crates/rusty-air-sdr-','').replace('../rust/rusty_air_sdr_','helper/'),path));
let start=0, selected=1, filtered=[];
function element(tag,text){const node=document.createElement(tag);node.textContent=text;return node}
const tabs=names.map((name,i)=>{
 const tab=element('button',name);$('nav').append(tab);
 tab.onclick=()=>{selected=i;refresh()};return tab;
});
function refresh(){
 const term=query.value.trim().toLowerCase(),counts=[0,0,0,0];
 filtered=rows.filter(r=>{
  if(pkg.value&&packageOf(r)!==pkg.value)return false;
  if(term&&!(r[0]+' '+r[2]).toLowerCase().includes(term))return false;
  counts[0]++;counts[r[3]]++;return !selected||r[3]===selected;
 });
 tabs.forEach((tab,i)=>{tab.replaceChildren(element('strong',fmt(counts[i])),names[i]);tab.setAttribute('aria-pressed',i===selected)});
 if(order.selectedIndex===1)filtered.sort((a,b)=>b[7]-a[7]);
 if(order.selectedIndex===2)filtered.sort((a,b)=>a[2].localeCompare(b[2]));
 start=0;render();
}
function showReview(name, heading, content) {
 const doc=docs[name], first=heading?doc.indexOf(heading):-1;
 $('#docname').textContent=content || name;
 $('dialog pre').textContent=first<0?doc:doc.slice(first).split('\\n## ')[0];
 $('dialog').showModal();$('dialog').scrollTop=0;
}
$('#timings').onclick=()=>showReview('responsiveness.md',null,'Lag measurements');
$('#scores').onclick=()=>showReview('README.md','## Weighted decisions','Weighted decisions');
function render(){
 const list=$('#list');list.replaceChildren();
 const n=filtered.length;
 $('output').textContent=n?fmt(start+1)+'–'+fmt(Math.min(start+size,n))+' of '+fmt(n)+' functions':'No matching functions';
 $('#prev').disabled=!start;$('#next').disabled=start+size>=n;
 for(const [path,line,name,status,work,peak,doc] of filtered.slice(start,start+size)){
  const row=element('div','');row.className='row';
  const source=element('b',name);source.append(element('small',path+':'+line));row.append(source);
  for(const [label,bound] of [['Time',work],['Peak memory',peak]]){
   const c=element('code','');c.append(element('label',label),bound||'Unresolved');row.append(c);
  }
  const info=element('div',names[status]),link=element('button',doc);
  link.className='doc';
  link.onclick=()=>showReview(doc);
  info.append(link);row.append(info);list.append(row);
 }
}
$('#prev').onclick=()=>{start-=size;render()};$('#next').onclick=()=>{start+=size;render()};
query.oninput=pkg.onchange=order.onchange=refresh;refresh();
</script></html>"""


def records(source):
    for row in csv.DictReader(source, delimiter="\t"):
        if row["category"] == "test" or row["status"] == "declaration":
            continue
        status = {"manual-local": 1, "open": 3, "slice-size": 2,
                  "copy-primitive-slice": 2, "scalar-expression": 2}[row["status"]]
        yield [row["source"], int(row["line"]), row["name"], status,
               row["time_O"] if status != 3 else "", row["peak_M"] if status != 3 else "",
               row["review"] if status == 1 else "function-audit.md", int(row["end_line"]) - int(row["line"]) + 1]


if __name__ == "__main__":
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("register", type=Path)
    parser.add_argument("html", type=Path)
    args = parser.parse_args()
    with args.register.open(encoding="utf8", newline="") as source:
        rows = list(records(source))
    root = Path(__file__).resolve().parents[1] / "docs" / "complexity"
    pages = {p.name: p for p in root.glob("*.md")}
    docs = {name: pages[name].read_text(encoding="utf8") for name in sorted({r[6] for r in rows} | {"README.md", "responsiveness.md"})}

    def js(value):
        return json.dumps(value, separators=(",", ":")).replace("<", r"\u003c")

    page = PAGE.replace("DOC_DATA", js(docs), 1).replace("DATA_ROWS", js(rows), 1)
    args.html.write_text(page, encoding="utf8")
