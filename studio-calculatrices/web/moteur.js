const moteur = (() => {
  const binary = Uint8Array.from(atob('__MOTEUR_WASM__'), char => char.charCodeAt(0));
  const { exports } = new WebAssembly.Instance(new WebAssembly.Module(binary));
  const encoder = new TextEncoder();

  function evaluer(expression, modeAngle) {
    const bytes = encoder.encode(expression);
    if (bytes.length > exports.input_capacity()) throw new SyntaxError('Expression trop longue');
    new Uint8Array(exports.memory.buffer, exports.input_ptr(), bytes.length).set(bytes);
    const seed = crypto.getRandomValues(new Uint32Array(1))[0];
    const angleCode = { DEG: 1, GRAD: 2 }[modeAngle] ?? 0;
    const status = exports.evaluate_expression(bytes.length, angleCode, seed);
    if (status === 1) throw new SyntaxError('Expression invalide');
    return status === 0 ? exports.result_at(0) : NaN;
  }

  function calculer(operation, a, b = 0) {
    const count = exports.calculate_arithmetic(operation, a, b);
    return Array.from({ length: count }, (_, index) => exports.result_at(index));
  }

  return {
    evaluer,
    fraction: value => calculer(0, value),
    radical: value => calculer(1, value),
    facteurs: value => calculer(2, value),
    diviseurs: value => calculer(3, value),
    divisionEuclidienne: (a, b) => calculer(4, a, b)
  };
})();
