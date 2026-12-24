function openClassWizForm(state, title, fields, submit, back = null) {
  state.appMode = 'EXTRA';
  state.extraApp = {
    kind: 'form', title, fields: fields.map(([label, value = '']) => ({ label, value: String(value) })),
    index: 0, editing: false, message: '', submit, back,
  };
}

function showClassWizRows(state, title, rows, { headers, drawing, back, tools, execute } = {}) {
  state.appMode = 'EXTRA';
  state.extraApp = { kind: 'rows', title, rows, headers, drawing, back, tools, execute, index: 0 };
}

function stepBackFromExtra(state) {
  if (state.extraApp.back) state.extraApp = state.extraApp.back;
  else state.appMode = 'Calculs';
}

function handleExtraAppKey(state, key) {
  const app = state.extraApp;
  if (key === 'retour' || key === 'ac') {
    if (app.kind === 'form' && app.editing) {
      app.fields[app.index].value = app.previous;
      app.editing = false;
    } else {
      stepBackFromExtra(state);
    }
    return;
  }
  const direction = { up: -1, down: 1, pageup: -4, pagedown: 4 }[key];
  if (direction) {
    const last = app.kind === 'form' ? app.fields.length : Math.max(0, app.rows.length - 1);
    app.index = Math.min(last, Math.max(0, app.index + direction));
    app.editing = false;
    return;
  }
  if (app.kind !== 'form') {
    if (['ok', 'exe', 'enter'].includes(key)) app.execute?.();
    return;
  }
  const field = app.fields[app.index];
  if (['ok', 'exe', 'enter'].includes(key)) {
    if (!field) {
      submitExtraForm(state);
    } else if (app.editing) {
      app.editing = false;
      app.index++;
      if (app.index === app.fields.length) submitExtraForm(state);
    } else {
      app.index++;
    }
    return;
  }
  if (!field) return;
  if (key === 'suppr') {
    if (!app.editing) app.previous = field.value;
    app.editing = true;
    field.value = field.value.slice(0, -1);
    return;
  }
  const char = /^[0-9]$/.test(key) ? key : {
    comma: ',', semi: ';', add: '+', sub: '-', neg: '-', mul: '*', div: '/',
    pow: '^', sq: '^2', x: 'x', lparen: '(', rparen: ')',
    sin: 'sin(', cos: 'cos(', tan: 'tan(', sqrt: 'sqrt(', sci: '*10^', frac: '/',
  }[key];
  if (char === undefined) return;
  if (!app.editing) {
    app.previous = field.value;
    field.value = '';
    app.editing = true;
  }
  if (field.value.length < 240) field.value += char;
  app.message = '';
}

function submitExtraForm(state) {
  const app = state.extraApp;
  try {
    app.submit(app.fields.map(field => field.value), app);
  } catch (error) {
    app.message = error.message || 'Valeur invalide';
    app.editing = false;
  }
}

function selectExtraField(index, event) {
  event.stopPropagation();
  calculatorState.extraApp.index = index;
  calculatorState.extraApp.editing = false;
  if (index === calculatorState.extraApp.fields.length) submitExtraForm(calculatorState);
  renderCalculator();
}

function renderClassWizExtra(app) {
  const header = '<div class="lcd-menu-header"><span>' + escapeHtml(app.title) + '</span><small>' +
    (app.kind === 'form' ? (app.message ? escapeHtml(app.message) : 'EXE') : 'Retour') + '</small></div>';
  if (app.kind === 'form') {
    const rows = [...app.fields, { label: 'Exécuter', value: '↵' }];
    const start = Math.min(Math.max(0, app.index - 3), Math.max(0, rows.length - 4));
    return header + '<div class="lcd-menu-list">' + rows.slice(start, start + 4).map((field, offset) => {
      const index = start + offset;
      const selected = index === app.index;
      return '<button type="button" class="lcd-menu-item' + (selected ? ' selected' : '') +
        '" onclick="selectExtraField(' + index + ', event)"><span>' + escapeHtml(field.label) +
        '</span><span class="lcd-value">' + escapeHtml(field.value) + (selected && app.editing ? '▏' : '') +
        '</span></button>';
    }).join('') + '</div>';
  }

  const rowCount = app.drawing ? 2 : 4;
  const start = Math.min(app.index, Math.max(0, app.rows.length - rowCount));
  const cell = (value, tag = 'td') => '<' + tag + '>' + escapeHtml(String(value)) + '</' + tag + '>';
  const table = app.rows.length ? '<table class="lcd-table-grid">' +
    (app.headers ? '<thead><tr>' + app.headers.map(value => cell(value, 'th')).join('') + '</tr></thead>' : '') +
    '<tbody>' + app.rows.slice(start, start + rowCount).map(row => '<tr>' + row.map(value => cell(value)).join('') + '</tr>').join('') +
    '</tbody></table>' : '';
  return header + (app.drawing ?? '') + table;
}

function normalizedClassWizFormula(value) {
  return String(value).trim().replaceAll(',', '.').replaceAll(';', ',').replaceAll('×', '*')
    .replaceAll('÷', '/').replaceAll('−', '-').replaceAll('√', 'sqrt').replaceAll('π', 'pi');
}

function expandClassWizFunctions(expression, state, depth = 0) {
  if (depth > 12) throw new Error('Définition circulaire');
  const call = /\b([fg])\s*\(/i.exec(expression);
  if (!call) return expression;
  const start = call.index + call[0].length;
  let end = start;
  let nesting = 1;
  for (; end < expression.length; end++) {
    if (expression[end] === '(') nesting++;
    if (expression[end] === ')' && --nesting === 0) break;
  }
  if (nesting !== 0) throw new Error('Parenthèse manquante');
  const definition = state.functions[call[1].toLowerCase()];
  if (!definition) throw new Error('Fonction non définie');
  const argument = moteur.evaluer(expandClassWizFunctions(expression.slice(start, end), state, depth + 1), state.angleMode);
  const body = normalizedClassWizFormula(definition).replace(/\bx\b/gi, '(' + argument + ')');
  const result = moteur.evaluer(expandClassWizFunctions(body, state, depth + 1), state.angleMode);
  const rest = expression.slice(0, call.index) + '(' + result + ')' + expression.slice(end + 1);
  return expandClassWizFunctions(rest, state, depth + 1);
}

function classWizNumber(state, formula) {
  const value = moteur.evaluer(expandClassWizFunctions(normalizedClassWizFormula(formula), state), state.angleMode);
  if (!Number.isFinite(value)) throw new Error('Valeur invalide');
  return value;
}

function openFunctionDefinition(state, name) {
  openClassWizForm(state, 'Définir ' + name + '(x)', [[name + '(x)', state.functions[name]]], ([value]) => {
    state.functions[name] = value;
    state.appMode = 'Calculs';
  });
}

function openFunctionTable(state) {
  openClassWizForm(state, 'Tableau de fonctions', [
    ['f(x)', state.functions.f], ['g(x)', state.functions.g], ['Début', state.funcStart],
    ['Fin', state.funcEnd], ['Pas', state.funcStep],
  ], ([f, g, startText, endText, stepText], form) => {
    if (!f && !g) throw new Error('Définir une fonction');
    const [start, end, step] = [startText, endText, stepText].map(value => classWizNumber(state, value));
    const count = Math.floor((end - start) / step + 1e-9) + 1;
    if (!(step > 0) || !(count >= 1 && count <= 400)) throw new Error('Plage invalide');
    const headers = ['x', ...(f ? ['f(x)'] : []), ...(g ? ['g(x)'] : [])];
    Object.assign(state, { functions: { f, g }, funcStart: start, funcEnd: end, funcStep: step });
    const evaluateAt = (value, expr) => {
      try {
        return formatSignedFrench(classWizNumber(state, expr.replace(/\bx\b/gi, '(' + value + ')')));
      } catch {
        return 'Err';
      }
    };
    const rows = Array.from({ length: count }, (_, index) => {
      const x = start + index * step;
      return [formatSignedFrench(x), ...[f, g].filter(Boolean).map(expr => evaluateAt(x, expr))];
    });
    showClassWizRows(state, 'Table de valeurs', rows, { headers, back: form });
  });
}

function openStatistics(state, paired) {
  const fields = [['x · séparés par ;', state.statistics.x ?? '']];
  if (paired) fields.push(['y · séparés par ;', state.statistics.y ?? '']);
  fields.push(['Effectifs · facultatif', state.statistics.weights ?? '']);
  openClassWizForm(state, paired ? 'Stats · deux variables' : 'Stats · une variable', fields, (values, form) => {
    const [xText, yText, weightText] = paired ? values : [values[0], '', values[1]];
    const series = text => text.split(';').map(value => classWizNumber(state, value));
    const x = series(xText);
    const y = paired ? series(yText) : [];
    const weights = weightText ? series(weightText) : x.map(() => 1);
    if (paired && y.length !== x.length) throw new Error('Séries de tailles différentes');
    if (weights.length !== x.length || weights.some(n => !Number.isInteger(n) || n < 1)) throw new Error('Effectifs invalides');
    const n = weights.reduce((sum, weight) => sum + weight, 0);
    const mean = values => values.reduce((sum, value, i) => sum + value * weights[i], 0) / n;
    const avg = mean(x);
    const vx = mean(x.map(value => (value - avg) ** 2));
    const rows = [['n', n], ['x̄', avg], ['σx', Math.sqrt(vx)], ['Min x', Math.min(...x)], ['Max x', Math.max(...x)]];
    if (paired) {
      const yavg = mean(y);
      const vy = mean(y.map(value => (value - yavg) ** 2));
      const covariance = mean(x.map((value, i) => (value - avg) * (y[i] - yavg)));
      rows.push(['ȳ', yavg], ['σy', Math.sqrt(vy)]);
      if (vx > 0) {
        const slope = covariance / vx;
        rows.push(['a', slope], ['b', yavg - slope * avg]);
        if (vy > 0) rows.push(['r', covariance / Math.sqrt(vx * vy)]);
      }
    }
    state.statistics = { x: xText, y: yText, weights: weightText };
    showClassWizRows(state, 'Résultats statistiques', rows.map(([label, value]) => [label, formatSignedFrench(value)]), { back: form });
  });
}

function solveClassWizLinear(rows) {
  const count = rows.length;
  const epsilon = 1e-10;
  const matrix = rows.map(row => {
    const scale = Math.max(...row.slice(0, count).map(Math.abs)) || 1;
    return row.map(value => value / scale);
  });
  let rank = 0;
  for (let col = 0; col < count; col++) {
    let pivot = rank;
    for (let row = rank + 1; row < count; row++) {
      if (Math.abs(matrix[row][col]) > Math.abs(matrix[pivot][col])) pivot = row;
    }
    if (Math.abs(matrix[pivot][col]) < epsilon) continue;
    [matrix[rank], matrix[pivot]] = [matrix[pivot], matrix[rank]];
    const divisor = matrix[rank][col];
    matrix[rank] = matrix[rank].map(value => value / divisor);
    for (let row = 0; row < count; row++) {
      if (row === rank) continue;
      const factor = matrix[row][col];
      matrix[row] = matrix[row].map((value, i) => value - factor * matrix[rank][i]);
    }
    rank++;
  }
  if (matrix.some(row => row.slice(0, count).every(value => Math.abs(value) < epsilon) && Math.abs(row[count]) >= epsilon)) {
    return [['Système', 'Aucune solution']];
  }
  if (rank < count) return [['Système', 'Solutions infinies']];
  return matrix.map((row, i) => ['xyzt'[i], formatSignedFrench(row[count])]);
}

function openLinearSystem(state, count) {
  const names = 'abcd'.slice(0, count) + 'e';
  const fields = Array.from({ length: count }, (_, index) => Array.from(names, name => [name + (index + 1)])).flat();
  openClassWizForm(state, 'Système · ' + count + ' inconnues', fields, (values, form) => {
    const coefficients = values.map(value => classWizNumber(state, value || '0'));
    const matrix = Array.from({ length: count }, (_, row) => coefficients.slice(row * names.length, (row + 1) * names.length));
    showClassWizRows(state, 'Solutions du système', solveClassWizLinear(matrix), { back: form });
  });
}

function openProportion(state, numerator) {
  openClassWizForm(state, numerator ? 'a/b = x/d' : 'a/b = c/x', [['a'], ['b'], [numerator ? 'd' : 'c']], (values, form) => {
    const [a, b, known] = values.map(value => classWizNumber(state, value));
    if (b === 0 || (numerator ? known === 0 : a === 0)) throw new Error('Rapport indéterminé');
    const result = numerator ? a / b * known : known / a * b;
    if (!numerator && result === 0) throw new Error('Aucune solution');
    const fraction = fractionForDisplay(result);
    const label = fraction?.den > 1 ? fraction.num + '/' + fraction.den : formatSignedFrench(result);
    showClassWizRows(state, 'Produit en croix', [['x', label]], { back: form });
  });
}

function mathBoxChoices(state) {
  return [
    cwChoice('Lancer de dés', () => openChance(state, true)),
    cwChoice('Pile ou face', () => openChance(state, false)),
    cwGroup('Droite graduée', [
      cwChoice('x = a', () => openNumberLine(state, 'point')),
      cwChoice('x ≤ a', () => openNumberLine(state, 'left')),
      cwChoice('x ≥ a', () => openNumberLine(state, 'right')),
      cwChoice('a ≤ x ≤ b', () => openNumberLine(state, 'interval')),
    ]),
    cwGroup('Cercle', [
      cwChoice('Cercle trigonométrique', () => openCircle(state, false)),
      cwChoice('Demi-cercle', () => openCircle(state, true)),
      cwChoice('Horloge', () => openClock(state)),
    ]),
  ];
}

function openChance(state, dice) {
  const fields = [['Nombre de lancers', '20']];
  if (dice) fields.push(['Nombre de dés', '1']);
  const title = dice ? 'Lancer de dés' : 'Pile ou face';
  openClassWizForm(state, title, fields, ([throwsText, diceText], form) => {
    const throws = classWizNumber(state, throwsText);
    const count = dice ? classWizNumber(state, diceText) : 1;
    if (!Number.isInteger(throws) || throws < 1 || throws > 500) throw new Error('Choisir entre 1 et 500');
    if (!Number.isInteger(count) || count < 1 || count > 3) throw new Error('Choisir entre 1 et 3 dés');
    const faces = dice ? 6 : 2;
    const totals = Array(faces * count + 1).fill(0);
    for (let i = 0; i < throws; i++) {
      let sum = 0;
      for (let die = 0; die < count; die++) sum += 1 + Math.floor(Math.random() * faces);
      totals[sum]++;
    }
    const rows = totals.slice(count).map((total, index) => [
      dice ? index + count : ['Pile', 'Face'][index], total, formatSignedFrench(100 * total / throws) + ' %',
    ]);
    showClassWizRows(state, title + ' · résultats', rows, { headers: ['Issue', 'Eff.', 'Fréq.'], back: form });
  });
}

function openNumberLine(state, type) {
  const fields = [['a', '0']];
  if (type === 'interval') fields.push(['b', '2']);
  openClassWizForm(state, 'Droite graduée', fields, ([aText, bText], form) => {
    const a = classWizNumber(state, aText);
    const b = bText === undefined ? a : classWizNumber(state, bText);
    if (a > b) throw new Error('a doit être inférieur à b');
    const x = type === 'interval' ? 45 : 105;
    const end = type === 'interval' ? 161 : x;
    const rayStart = type === 'left' ? 12 : x;
    const rayEnd = type === 'right' ? 198 : end;
    const pin = point => '<circle cx="' + point + '" cy="22" r="3.5" fill="currentColor"/>';
    const drawing = '<svg class="lcd-graph" role="img" aria-label="Droite graduée" viewBox="0 0 210 42">' +
      '<path d="M8 22H202m-5-4 5 4-5 4M45 18v8m60-8v8m56-8v8" fill="none" stroke="currentColor" opacity=".55"/>' +
      '<path d="M' + rayStart + ' 22H' + rayEnd + '" fill="none" stroke="currentColor" stroke-width="3"/>' +
      pin(x) + (type === 'interval' ? pin(end) : '') + '</svg>';
    const left = formatSignedFrench(a);
    const interval = type === 'interval' ? left + ' ≤ x ≤ ' + formatSignedFrench(b) :
      { point: 'x = ', left: 'x ≤ ', right: 'x ≥ ' }[type] + left;
    showClassWizRows(state, 'Droite graduée', [[interval]], { drawing, back: form });
  });
}

function openCircle(state, semicircle) {
  openClassWizForm(state, semicircle ? 'Demi-cercle' : 'Cercle trigonométrique', [['Angle en degrés', '30']], ([text], form) => {
    const angle = classWizNumber(state, text);
    if (semicircle && (angle < 0 || angle > 180)) throw new Error('Choisir entre 0 et 180°');
    const theta = (angle % 360) * Math.PI / 180;
    const x = (58 + 22 * Math.cos(theta)).toFixed(2);
    const y = (28 - 22 * Math.sin(theta)).toFixed(2);
    const arc = semicircle ? '<path d="M36 28a22 22 0 0 1 44 0"/>' : '<circle cx="58" cy="28" r="22"/>';
    const drawing = '<svg class="lcd-graph" role="img" aria-label="Angle sur le cercle" viewBox="0 0 116 56">' +
      '<g fill="none" stroke="currentColor">' + arc + '<path d="M29 28h58m-29-25v50" opacity=".35"/>' +
      '<path d="M58 28L' + x + ' ' + y + '" stroke-width="2"/></g></svg>';
    showClassWizRows(state, 'Angle · ' + formatSignedFrench(angle) + '°', [
      ['sin', formatSignedFrench(Math.sin(theta))], ['cos', formatSignedFrench(Math.cos(theta))],
    ], { drawing, back: form });
  });
}

function openClock(state) {
  openClassWizForm(state, 'Horloge', [['Heures', '3'], ['Minutes', '20']], ([h, m], form) => {
    const hour = classWizNumber(state, h);
    const minute = classWizNumber(state, m);
    if (!Number.isInteger(hour) || hour < 0 || hour > 23 || !Number.isInteger(minute) || minute < 0 || minute > 59) {
      throw new Error('Heure invalide');
    }
    const a = 30 * (hour % 12) + minute / 2;
    const b = minute * 6;
    const delta = Math.abs(a - b);
    const hand = (angle, length) => '<path transform="rotate(' + angle + ' 40 27)" d="M40 27v-' + length + '"/>';
    const drawing = '<svg class="lcd-graph" role="img" aria-label="Horloge" viewBox="0 0 80 54">' +
      '<g fill="none" stroke="currentColor"><circle cx="40" cy="27" r="21"/>' +
      hand(a, 12) + hand(b, 18) + '</g></svg>';
    showClassWizRows(state, 'Horloge', [['Angle', Math.min(delta, 360 - delta) + '°']], { drawing, back: form });
  });
}

const ALGO_COMMANDS = [
  { id: 'advance', label: 'Avancer de', fields: [['Distance', '30']] },
  { id: 'turn', label: 'Tourner de', fields: [['Angle', '90']] },
  { id: 'go', label: 'Aller à x;y', fields: [['x', '0'], ['y', '0']] },
  { id: 'pen', label: 'Stylo écrit', fields: [] },
  { id: 'up', label: 'Stylo levé', fields: [] },
];

function openAlgorithm(state) {
  const addCommand = command => {
    if (state.algorithm.commands.length >= 30) return;
    const store = args => {
      state.algorithm.commands.push({ id: command.id, label: command.label, args });
      openAlgorithm(state);
    };
    if (!command.fields.length) store([]);
    else openClassWizForm(state, command.label, command.fields, values => store(values.map(value => classWizNumber(state, value))), state.extraApp);
  };
  const run = () => runClassWizAlgorithm(state);
  const rows = state.algorithm.commands.map(command => [command.label, command.args.join(' ; ')]);
  showClassWizRows(state, 'Algo · script', rows.length ? rows : [['OUTILS', 'Ajouter une commande']], {
    execute: run,
    tools: () => [
      ...ALGO_COMMANDS.map(command => cwChoice(command.label, () => addCommand(command))),
      cwChoice('Répéter le script', () => openClassWizForm(state, 'Répéter le script', [['Répétitions', state.algorithm.repeat]], ([text]) => {
        const count = classWizNumber(state, text);
        if (!Number.isInteger(count) || count < 1 || count > 30) throw new Error('Choisir entre 1 et 30');
        state.algorithm.repeat = count;
        openAlgorithm(state);
      }, state.extraApp), '×' + state.algorithm.repeat),
      cwChoice('Retirer la dernière ligne', () => { state.algorithm.commands.pop(); openAlgorithm(state); }),
      cwChoice('Exécuter', run),
    ],
  });
}

function runClassWizAlgorithm(state) {
  let x = 0, y = 0, angle = 0, pen = false;
  const segments = [];
  const move = (nextX, nextY) => {
    if (pen) segments.push([x, y, nextX, nextY]);
    x = nextX;
    y = nextY;
  };
  for (let repeat = 0; repeat < state.algorithm.repeat; repeat++) {
    for (const { id, args } of state.algorithm.commands) {
      if (id === 'advance') move(x + args[0] * Math.cos(angle), y + args[0] * Math.sin(angle));
      else if (id === 'go') move(args[0], args[1]);
      else if (id === 'turn') angle = (angle + (args[0] % 360) * Math.PI / 180) % (2 * Math.PI);
      else pen = id === 'pen';
    }
  }
  const limit = Math.max(10, Math.abs(x), Math.abs(y), ...segments.flat().map(Math.abs));
  if (!Number.isFinite(limit)) {
    showClassWizRows(state, 'Algo · tracé', [['Coordonnées', 'Hors limites']], { back: state.extraApp });
    return;
  }
  const mapX = value => (105 + 27 * (value / limit)).toFixed(2);
  const mapY = value => (29 - 27 * (value / limit)).toFixed(2);
  const paths = segments.map(([a, b, c, d]) => 'M' + mapX(a) + ' ' + mapY(b) + 'L' + mapX(c) + ' ' + mapY(d)).join(' ');
  const drawing = '<svg class="lcd-graph" role="img" aria-label="Tracé du programme" viewBox="0 0 210 58">' +
    '<path d="' + paths + '" fill="none" stroke="currentColor" stroke-width="1.5"/>' +
    '<circle cx="' + mapX(x) + '" cy="' + mapY(y) + '" r="2.5" fill="currentColor"/></svg>';
  showClassWizRows(state, 'Algo · tracé', [['x', formatSignedFrench(x)], ['y', formatSignedFrench(y)]], { drawing, back: state.extraApp });
}
