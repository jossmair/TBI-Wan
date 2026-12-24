// Validate the real embedded calculator modules without launching any GUI.
const fs = require('node:fs');
const crypto = require('node:crypto');
const assert = require('node:assert/strict');
const marker = /AGFzbQ[A-Za-z0-9+/=]+/g;
const sha = x => crypto.createHash('sha256').update(x).digest('hex');
function splitHtml(file) {
  const html = fs.readFileSync(file, 'utf8');
  const matches = [...html.matchAll(marker)];
  assert.equal(matches.length, 1, 'Expected one embedded WASM module');
  return { html: html.replace(matches[0][0], '__WASM__'), wasm: Buffer.from(matches[0][0], 'base64') };
}
const original = splitHtml(process.argv[2]);
assert.equal(sha(original.wasm), 'b01e90224a4e03bc5d44fb82cdbf95a6a43a4f71e593f9b437094c0311e386f5');
const variants = [['locally-tested snapshot', original.wasm]];
if (process.argv[3]) {
  const compiled = splitHtml(process.argv[3]);
  const strip = s => s.replace(/\r\n/g, '\n');
  assert.equal(strip(compiled.html), strip(original.html), 'HTML, CSS, JS, images, fonts or notices differ outside compiled WASM');
  console.log('HTML/CSS/JS/images/fonts/notices match outside WASM, ignoring line endings only');
  variants.push(['current CI build', compiled.wasm]);
}
if (process.argv[4]) variants.push(['historical 1.92.0 compiler build', fs.readFileSync(process.argv[4])]);
const approx = (v, expected) => assert.ok(Math.abs(v-expected) < 1e-10, `Expected ${expected}, received ${v}`);
let count = 0;
for (const [label, binary] of variants) {
  const module = new WebAssembly.Module(binary);
  const x = new WebAssembly.Instance(module).exports;
  const expressions = [
    ['-2^2 + 2(3+4) + 2^3^2',1,522],
    ['(1/2)/(3/4+1/5)',1,10/19],
    ['pgcd(84,126) + ppcm(6,8) + fact(3)',1,72],
    ['2e-6 * 5e5 + sqrt(81)',1,10],
    ['cos(60)',1,0.5],['sin(pi/2)',0,1],['sin(100)',2,1],
    ['npr(5,2) + ncr(5,2)',1,30],['ranint(5,5)',1,5]
  ];
  function run(expr, mode) {
    const data = Buffer.from(expr,'utf8');
    assert.ok(data.length <= x.input_capacity());
    new Uint8Array(x.memory.buffer, x.input_ptr(), data.length).set(data);
    return x.evaluate_expression(data.length, mode, 1);
  }
  for(const [expr, mode, value] of expressions) {
    assert.equal(run(expr,mode),0,expr); approx(x.result_at(0),value); count++;
  }
  for(const expr of ['1+','2 3','sqrt()','1,2','1;2','globalThis.alert(1)']) {
    assert.equal(run(expr,1),1,expr); count++;
  }
  for(const expr of ['1/0','tan(90)']) { assert.equal(run(expr,1),2,expr); count++; }
  const ops = [
    [0,84/126,0,[2,3]], [0,-10/19,0,[-10,19]], [1,72,0,[6,2]],
    [2,252,0,[2,2,3,2,7,1]], [3,36,0,[1,2,3,4,6,9,12,18,36]],
    [4,143,12,[11,11]], [4,-143,12,[-12,1]]
  ];
  for (const [op,a,b,expected] of ops) {
    const n=x.calculate_arithmetic(op,a,b);
    assert.equal(n,expected.length);
    assert.deepEqual(Array.from({length:n},(_,i)=>x.result_at(i)),expected);
    count++;
  }
  console.log(label, 'WASM SHA256', sha(binary), 'snapshot-byte-equal', binary.equals(original.wasm));
}
console.log(count, 'calculator assertions passed');
