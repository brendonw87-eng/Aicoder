// Run from repository root: node --test tests/workspace_stream.cjs
const {test}=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs');
const vm=require('node:vm');
const source=fs.readFileSync('src/workspace_mode.rs','utf8');
const start=source.indexOf('async function readEvents(');
const end=source.indexOf('\nlet controller=',start);
assert.ok(start>=0&&end>start,'production parser not found');
const parse=vm.runInNewContext(source.slice(start,end)+'\nreadEvents',{TextDecoder});
const encoder=new TextEncoder();
function stream(bytes,step=1){
 return new ReadableStream({start(c){for(let i=0;i<bytes.length;i+=step)c.enqueue(bytes.slice(i,i+step));c.close();}});
}
const valid='{"type":"delta","text":"Hello 🌏"}\n{"type":"delta","text":"\\nworld"}\n{"type":"done"}\n';
test('fragmented UTF-8 and NDJSON',async()=>{let out='';await parse(stream(encoder.encode(valid)),t=>out+=t);assert.equal(out,'Hello 🌏\nworld');});
test('coalesced events',async()=>{let out='';await parse(stream(encoder.encode(valid),4096),t=>out+=t);assert.equal(out,'Hello 🌏\nworld');});
for(const [name,input] of [
 ['missing terminal','{"type":"delta","text":"x"}\n'],
 ['truncated terminal','{"type":"done"}'],
 ['event after terminal','{"type":"done"}\n{"type":"delta","text":"x"}\n'],
 ['duplicate terminal','{"type":"done"}\n{"type":"done"}\n'],
 ['provider failure','{"type":"error","message":"failed"}\n'],
 ['non-string delta','{"type":"delta","text":42}\n{"type":"done"}\n'],
 ['invalid JSON','oops\n'],
 ['oversized event',JSON.stringify({type:'delta',text:'x'.repeat(1048577)})+'\n'],
])test(name,async()=>{await assert.rejects(parse(stream(encoder.encode(input),4096),()=>{}));});
test('invalid UTF-8',async()=>{await assert.rejects(parse(stream(Uint8Array.of(255)),()=>{}));});
