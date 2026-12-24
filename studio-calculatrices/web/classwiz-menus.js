function cwChoice(label, apply, detail = '') {
  return { label, apply, detail };
}

function cwGroup(label, items, detail = '') {
  return { label, items, detail };
}

function openClassWizHome(state) {
  openLcdMenu(state, 'Accueil', [
    cwChoice('Calcul', () => { state.appMode = 'Calculs'; }, '±'),
    cwGroup('Stats', [
      cwChoice('Une variable', () => openStatistics(state, false)),
      cwChoice('Deux variables', () => openStatistics(state, true)),
    ], 'Σ'),
    cwChoice('Tableur', () => { state.appMode = 'SHEET'; state.sheetEditing = false; }, '▦'),
    cwChoice('Tabl fonct', () => openFunctionTable(state), 'f(x)'),
    cwGroup('Équation', [cwGroup('Systèmes linéaires', [2, 3, 4].map(count =>
      cwChoice(count + ' inconnues', () => openLinearSystem(state, count))))], '≟'),
    cwGroup('Prod. croix', [
      cwChoice('a/b = x/d', () => openProportion(state, true)),
      cwChoice('a/b = c/x', () => openProportion(state, false)),
    ], '∶'),
    cwChoice('Algo', () => openAlgorithm(state), '↱'),
    cwGroup('Math Box', mathBoxChoices(state), '◇'),
  ], { layout: 'apps' });
}

function openClassWizSettings(state) {
  const settings = state.settings;
  const mark = active => active ? '✓' : '';
  const choices = (values, current, set) => values.map(([label, value]) =>
    cwChoice(label, () => set(value), mark(current === value)));
  const formats = [
    ['Naturel · exact', 'natural-exact'], ['Naturel · décimal', 'natural-decimal'],
    ['Linéaire · exact', 'linear-exact'], ['Linéaire · décimal', 'linear-decimal'],
  ];
  openLcdMenu(state, 'Configuration', [
    cwGroup('Paramètre calcul', [
      cwGroup('Saisie / résultat', choices(formats, settings.io, value => { settings.io = value; })),
      cwGroup('Unité d’angle', choices([['Degré', 'DEG'], ['Radian', 'RAD'], ['Grade', 'GRAD']],
        state.angleMode, value => { state.angleMode = value; }), state.angleMode),
      cwGroup('Arrondi', [
        ...choices([['Norm 1', 'norm1'], ['Norm 2', 'norm2']], settings.rounding,
          value => { settings.rounding = value; }),
        ...[['Fix', 0, 9], ['Sci', 1, 10]].map(([label, first, last]) => cwGroup(label,
          Array.from({ length: last - first + 1 }, (_, index) => {
            const digits = first + index;
            const mode = label.toLowerCase();
            return cwChoice(String(digits), () => {
              settings.rounding = mode;
              settings.digits = digits;
            }, mark(settings.rounding === mode && settings.digits === digits));
          }))),
      ]),
      cwGroup('Séparation des chiffres', choices([['Désactivée', false], ['Activée', true]],
        settings.groupDigits, value => { settings.groupDigits = value; })),
    ]),
    cwGroup('Paramètre système', [cwGroup('Contraste', choices([
      ['Très doux', 0.85], ['Doux', 0.92], ['Normal', 1], ['Fort', 1.14], ['Très fort', 1.3],
    ], settings.contrast, value => { settings.contrast = value; }))]),
    cwGroup('Réinitialiser', [
      cwGroup('Réglages et données', [cwChoice('Réinitialiser', () => {
        const vars = state.vars;
        Object.assign(state, createInitialCalcState(), { vars });
      })]),
      cwGroup('Mémoire des variables', [cwChoice('Effacer les variables', () => {
        state.vars = createInitialCalcState().vars;
      })]),
      cwGroup('Tout réinitialiser', [cwChoice('Réinitialiser', () => {
        Object.assign(state, createInitialCalcState());
      })]),
    ]),
    cwChoice('Aide clavier', () => showClassWizRows(state, 'Aide clavier', [
      ['Flèches', 'Naviguer'], ['OK / EXE', 'Valider'], ['Retour', 'Revenir'],
      ['AC', 'Effacer'], ['Seconde + AC', 'Éteindre'],
    ])),
  ]);
}

function openClassWizFormat(state) {
  const result = state.standardResult ?? state.lastResult;
  if (!result || ['error', 'verify', 'euclid', 'divisors'].includes(result.type)) return;
  const value = getNumericValueFromResult(state);
  if (!Number.isFinite(value)) return;
  const change = (label, mode) => cwChoice(label, () => applyDisplayFormatMode(state, mode));
  const items = [change('Standard', 'standard'), change('Décimal', 'decimal')];
  if (Number.isInteger(value) && Math.abs(value) >= 2 && Math.abs(value) <= 1e12) {
    items.push(change('Facteurs premiers', 'decomp'));
  }
  if (fractionForDisplay(value)?.den > 1 && !['radical', 'pi_frac'].includes(result.type)) {
    items.push(change('Fractionnaire', 'fraction'));
  }
  items.push(change('Notation scientifique', 'sci'), change('Sexagésimal', 'dms'));
  openLcdMenu(state, 'Format', items);
}

function openClassWizCatalog(state) {
  const insert = (label, fn) => cwChoice(label, () => {
    insertTokensAtCursor(state, [{ t: 'func', v: fn }, { t: 'char', v: '(' }]);
  });
  const symbol = (label, token) => cwChoice(label, () => insertTokensAtCursor(state, [token]));
  if (state.appMode === 'SHEET') {
    openLcdMenu(state, 'Catalogue · Tableur', sheetFormulaChoices(state));
    return;
  }
  if (state.appMode !== 'Calculs') return;
  openLcdMenu(state, 'Catalogue', [
    cwGroup('Analyse de fonction', [
      symbol('Reste · division euclidienne', { t: 'op', v: '├' }),
      cwChoice('Simplification', () => executeSemanticAction(state, { type: 'simp' })),
      insert('Logarithme', 'log'), insert('Logarithme naturel', 'ln'),
    ]),
    cwGroup('Probabilité', [
      symbol('Pourcentage', { t: 'char', v: '%' }), insert('Factorielle', 'fact'),
      insert('Permutation', 'nPr'), insert('Combinaison', 'nCr'),
      symbol('Nombre aléatoire', { t: 'char', v: 'Ran#' }), insert('Entier aléatoire', 'RanInt'),
    ]),
    cwGroup('Calculs numériques', [
      insert('PGCD', 'PGCD'), insert('PPCM', 'PPCM'), insert('Valeur absolue', 'Abs'),
      insert('Troncature', 'EntEc'), insert('Arrondi', 'Arrond'), insert('Partie entière', 'Ent'),
    ]),
    cwGroup('Angles et coordonnées', [
      insert('Rayon polaire', 'Pol'), insert('Abscisse cartésienne', 'Rec'),
      cwChoice('Degrés, minutes, secondes', () => applyDisplayFormatMode(state, 'dms')),
    ]),
    cwGroup('Trigonométrie', [
      insert('Sinus', 'sin'), insert('Cosinus', 'cos'), insert('Tangente', 'tan'),
      insert('Arc sinus', 'arcsin'), insert('Arc cosinus', 'arccos'), insert('Arc tangente', 'arctan'),
    ]),
    cwGroup('Constantes et mémoire', [
      symbol('Pi · π', { t: 'char', v: 'π' }), symbol('Constante e', { t: 'char', v: 'e' }),
      symbol('Réponse · Rép', { t: 'char', v: 'Rép' }), symbol('Réponse antérieure', { t: 'char', v: 'Pré-Rép' }),
    ]),
  ]);
}

function openClassWizVariables(state) {
  openLcdMenu(state, 'Variables', Object.entries(state.vars).map(([name, value]) =>
    cwGroup(name, [
      cwChoice('Rappeler ' + name, () => {
        if (state.appMode === 'Calculs') insertTokensAtCursor(state, [{ t: 'char', v: name }]);
      }),
      cwChoice('Affecter le résultat à ' + name, () => {
        const result = getNumericValueFromResult(state);
        if (Number.isFinite(result) && state.lastResult.type !== 'error') state.vars[name] = result;
      }),
    ], formatSignedFrench(value))));
}

function openClassWizFunctions(state) {
  openLcdMenu(state, 'Fonctions', ['f', 'g'].flatMap(name => [
    cwChoice('Définir ' + name + '(x)', () => openFunctionDefinition(state, name)),
    cwChoice('Insérer ' + name + '(x)', () => {
      state.appMode = 'Calculs';
      insertTokensAtCursor(state, [{ t: 'func', v: name }, { t: 'char', v: '(' }]);
    }),
  ]));
}

function sheetFormulaChoices(state) {
  return [
    cwGroup('Insérer une référence', SHEET_COLS.map(column => cwChoice(column, () => {
      state.sheetBuffer = (state.sheetEditing ? state.sheetBuffer : '=') + column;
      state.sheetEditing = true;
    }))),
    ...[['Somme', '=SOMME('], ['Moyenne', '=MOYENNE(']].map(([label, prefix]) =>
      cwChoice(label, () => {
        state.sheetBuffer = prefix;
        state.sheetEditing = true;
      })),
  ];
}

function openClassWizTools(state) {
  if (state.appMode === 'SHEET') {
    openLcdMenu(state, 'Outils · Tableur', [
      ...sheetFormulaChoices(state),
      cwChoice('Supprimer la cellule', () => { delete state.sheet[SHEET_COLS[state.sheetCol] + state.sheetRow]; }),
      cwGroup('Effacer le tableau', [cwChoice('Effacer les cellules', () => { state.sheet = {}; })]),
    ]);
  } else if (state.appMode === 'EXTRA' && state.extraApp.tools) {
    openLcdMenu(state, 'Outils · ' + state.extraApp.title, state.extraApp.tools());
  } else if (state.appMode === 'EXTRA') {
    openLcdMenu(state, 'Outils', [cwChoice('Revenir à la saisie', () => stepBackFromExtra(state))]);
  } else {
    openLcdMenu(state, 'Outils · Calcul', [
      cwGroup('Simplification', [
        cwChoice('Automatique', () => { state.simplify = 'auto'; }, state.simplify === 'auto' ? '✓' : ''),
        cwChoice('Manuelle', () => { state.simplify = 'manual'; }, state.simplify === 'manual' ? '✓' : ''),
      ]),
      cwChoice('Vérification', () => { state.verify = !state.verify; }, state.verify ? 'Activée' : 'Désactivée'),
      cwChoice('Annuler la saisie', () => {
        if (!state.lastEdit) return;
        Object.assign(state, state.lastEdit, { lastEdit: null, standardResult: null });
      }),
      cwChoice('Historique', () => openCalculationHistory(state)),
      cwChoice('Liste des diviseurs', () => executeSemanticAction(state, { type: 'divisors' })),
    ]);
  }
}

function openCalculationHistory(state) {
  if (!state.history.length) {
    showClassWizRows(state, 'Historique', [['Calculs', 'Aucun résultat']]);
    return;
  }
  openLcdMenu(state, 'Historique', [...state.history].reverse().map(entry =>
    cwChoice(linearTokenText(entry.tokens), () => {
      state.tokens = structuredClone(entry.tokens);
      state.cursorPos = state.tokens.length;
      state.lastResult = entry.result;
      state.lastExactResult = entry.exact;
      state.standardResult = entry.standard;
    }, formatSignedFrench(entry.value))));
}
