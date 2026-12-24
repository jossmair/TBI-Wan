    const calculatorState = createInitialCalcState();

    function createInitialCalcState() {
      return {
        powered: true,
        shift: false,
        alpha: false,
        angleMode: 'DEG',
        settings: { io: 'natural-exact', rounding: 'norm2', digits: 3, contrast: 1, groupDigits: false },
        verify: false,
        simplify: 'auto',
        lastEdit: null,
        history: [],
        standardResult: null,
        previousAns: 0,
        extraApp: null,
        statistics: {},
        algorithm: { commands: [], repeat: 1 },
        appMode: 'Calculs',       // 'Calculs' | 'SHEET' | 'EXTRA'
        tokens: [],
        cursorPos: 0,
        lastResult: { type: 'number', value: 0 },
        lastExactResult: null,
        displayFormat: 'standard',
        ans: 0,
        memoryM: 0,
        vars: { A: 0, B: 0, C: 0, D: 0, E: 0, F: 0, x: 0, y: 0, z: 0 },
        activeMenu: null,
        functions: { f: '2*x+3', g: '' },
        funcStart: -2,
        funcEnd: 4,
        funcStep: 1,
        sheet: {},
        sheetRow: 1,
        sheetCol: 0,
        sheetEditing: false,
        sheetBuffer: ''
      };
    }

    /* ============================================================================
       MENUS INTERACTIFS LCD & APPLICATIONS COLLÈGE (f(x), TABLEUR, ARITHMÉTIQUE)
       ============================================================================ */
    function openLcdMenu(state, title, items, { layout = 'list', parent = null } = {}) {
      state.activeMenu = { title, items, selectedIndex: 0, layout, parent };
    }

    function closeLcdMenu(state) {
      state.activeMenu = null;
    }

    function backLcdMenu(state) {
      state.activeMenu = state.activeMenu?.parent ?? null;
    }

    function handleMenuKey(state, keyId) {
      const menu = state.activeMenu;
      const isGrid = menu.layout === 'apps';
      const step = isGrid ? 2 : 1;
      const delta = { up: -step, down: step, pageup: -4, pagedown: 4 }[keyId];
      const last = menu.items.length - 1;
      if (delta || (isGrid && (keyId === 'left' || keyId === 'right'))) {
        const move = delta ?? (keyId === 'left' ? -1 : 1);
        menu.selectedIndex = Math.max(0, Math.min(last, menu.selectedIndex + move));
      } else if (keyId === 'retour' || keyId === 'left') {
        backLcdMenu(state);
      } else if (keyId === 'ac') {
        closeLcdMenu(state);
      } else if (['ok', 'exe', 'enter', 'right'].includes(keyId)) {
        confirmLcdMenuSelection(state);
      } else if (/^[1-9]$/.test(keyId) && Number(keyId) <= menu.items.length) {
        menu.selectedIndex = Number(keyId) - 1;
        confirmLcdMenuSelection(state);
      }
    }

    function confirmLcdMenuSelection(state) {
      const menu = state.activeMenu;
      const chosen = menu?.items[menu.selectedIndex];
      if (!chosen) return;
      if (chosen.items) {
        openLcdMenu(state, chosen.label, chosen.items, { parent: menu });
      } else {
        closeLcdMenu(state);
        chosen.apply();
      }
    }

    const SHEET_COLS = ['A', 'B', 'C', 'D', 'E'];
    const SHEET_ROWS = 45;

    function evalSheetCell(state, ref, seen = new Set(), values = new Map()) {
      const key = ref.toUpperCase();
      if (seen.has(key)) return '#CYCLE';
      if (values.has(key)) return values.get(key);
      const raw = state.sheet[key];
      if (raw === undefined || raw === null || String(raw).trim() === '') return '';
      const str = String(raw).trim();
      if (!str.startsWith('=')) {
        const n = Number(str.replace(',', '.'));
        return Number.isFinite(n) ? n : str;
      }
      seen.add(key);
      let f = str.slice(1).trim();
      let err = false;

      f = f.replace(/\b(SOMME|SUM|MOYENNE|AVG)\(([A-E](?:[1-9]|[1-3]\d|4[0-5])):([A-E](?:[1-9]|[1-3]\d|4[0-5]))\)/gi, (_, fn, a, b) => {
        const c1 = SHEET_COLS.indexOf(a[0].toUpperCase()), r1 = Number(a.slice(1));
        const c2 = SHEET_COLS.indexOf(b[0].toUpperCase()), r2 = Number(b.slice(1));
        const vals = [];
        for (let c = Math.min(c1, c2); c <= Math.max(c1, c2); c++) {
          for (let r = Math.min(r1, r2); r <= Math.max(r1, r2); r++) {
            const v = evalSheetCell(state, `${SHEET_COLS[c]}${r}`, new Set(seen), values);
            if (v === '#CYCLE' || v === '#ERR') err = true;
            if (typeof v === 'number' && Number.isFinite(v)) vals.push(v);
          }
        }
        if (!vals.length) return '0';
        const sum = vals.reduce((acc, x) => acc + x, 0);
        return (fn.toUpperCase().startsWith('MOY') || fn.toUpperCase() === 'AVG') ? String(sum / vals.length) : String(sum);
      });

      f = f.replace(/\b([A-E])([1-9]|[1-3]\d|4[0-5])\b/gi, (_, col, row) => {
        const v = evalSheetCell(state, `${col.toUpperCase()}${row}`, new Set(seen), values);
        if (v === '#CYCLE' || v === '#ERR') { err = true; return '0'; }
        if (v === '') return '0';
        if (typeof v === 'number') return `(${v})`;
        err = true;
        return '0';
      });
      let result = '#ERR';
      if (!err) {
        try { result = classWizNumber(state, f); } catch {}
      }
      values.set(key, result);
      return result;
    }

    function applyDisplayFormatMode(state, modeId) {
      state.displayFormat = modeId;
      if (modeId === 'decomp') {
        applyPrimeDecomposition(state);
        return;
      }
      if (modeId === 'decimal') {
        const num = getNumericValueFromResult(state);
        if (num !== null) state.lastResult = { type: 'number', value: num };
        return;
      }
      if (modeId === 'sci') {
        const num = getNumericValueFromResult(state);
        if (num !== null) state.lastResult = { type: 'sci_forced', value: num };
        return;
      }
      if (modeId === 'mixed') {
        if (state.lastExactResult && state.lastExactResult.type === 'fraction') {
          const { num, den } = state.lastExactResult;
          const sign = num < 0 ? -1 : 1;
          const absN = Math.abs(num);
          const whole = Math.floor(absN / den);
          const rem = absN % den;
          state.lastResult = (whole > 0 && rem > 0)
            ? { type: 'mixed_fraction', sign, whole, num: rem, den }
            : state.lastExactResult;
        }
        return;
      }
      if (modeId === 'fraction') {
        const value = getNumericValueFromResult(state);
        const ratio = fractionForDisplay(value);
        if (ratio) state.lastResult = { type: 'fraction', ...ratio, approx: value };
        return;
      }
      if (modeId === 'dms') {
        const value = getNumericValueFromResult(state);
        if (Number.isFinite(value)) {
          const centiseconds = Math.round(Math.abs(value) * 360000);
          const deg = Math.floor(centiseconds / 360000);
          const min = Math.floor(centiseconds / 6000) % 60;
          const sec = centiseconds % 6000 / 100;
          state.lastResult = { type: 'dms', negative: value < 0, deg, min, sec, value };
        }
        return;
      }
      if (state.standardResult) state.lastResult = state.standardResult;
    }

    function getNumericValueFromResult(state) {
      if (!state.lastResult) return state.ans;
      if (typeof state.lastResult.value === 'number') return state.lastResult.value;
      if (typeof state.lastResult.approx === 'number') return state.lastResult.approx;
      return state.ans;
    }

    function cycleFormatOnStandardModels(state) {
      if (!state.lastExactResult) {
        if (state.lastResult && state.lastResult.type === 'sci_forced') {
          state.lastResult = { type: 'number', value: state.lastResult.value };
        } else if (state.lastResult && state.lastResult.type === 'number' && state.lastResult.value !== 0) {
          state.lastResult = { type: 'sci_forced', value: state.lastResult.value };
        }
        return;
      }

      if (state.displayFormat === 'standard') {
        applyDisplayFormatMode(state, 'decimal');
      } else if (state.displayFormat === 'decimal' && state.lastExactResult.type === 'fraction' && Math.abs(state.lastExactResult.num) > state.lastExactResult.den) {
        applyDisplayFormatMode(state, 'mixed');
      } else {
        applyDisplayFormatMode(state, 'standard');
      }
    }

    /* ============================================================================
       FORMATAGE NUMÉRIQUE À LA FRANÇAISE
       ============================================================================ */
    function formatPlainFrenchDecimal(absVal) {
      let str = absVal.toString();
      if (str.includes('e')) {
        str = absVal.toFixed(10).replace(/\.?0+$/, '');
      }
      const parts = str.split('.');
      if (calculatorState.settings.groupDigits) parts[0] = parts[0].replace(/\B(?=(\d{3})+(?!\d))/g, '\u202F');
      return parts.length > 1 ? `${parts[0]},${parts[1]}` : parts[0];
    }

    function formatSignedFrench(num) {
      if (!Number.isFinite(num)) return 'Err';
      if (Math.abs(num) < 1e-12) return '0';
      const rounded = Number(Math.abs(num).toPrecision(8));
      return `${num < 0 ? '−' : ''}${formatPlainFrenchDecimal(rounded)}`;
    }

    function formatFrenchNumberHTML(num, forceScientific = false) {
      if (num === null || num === undefined || Number.isNaN(num)) {
        return `<span class="math-expr">Erreur</span>`;
      }
      if (!Number.isFinite(num)) {
        return `<span class="math-expr">${num > 0 ? '∞' : '−∞'}</span>`;
      }
      if (num === 0 && (calculatorState.settings.rounding !== 'fix' || forceScientific)) {
        return `<span class="math-expr">0</span>`;
      }

      const isNeg = num < 0;
      const absVal = Math.abs(num);

      const settings = calculatorState.settings;
      if (settings.rounding === 'fix' && !forceScientific && absVal < 1e21) {
        const [whole, fraction] = absVal.toFixed(settings.digits).split('.');
        const grouped = settings.groupDigits ? whole.replace(/\B(?=(\d{3})+(?!\d))/g, '\u202F') : whole;
        return '<span class="math-expr">' + (isNeg ? '−' : '') + grouped + (fraction === undefined ? '' : ',' + fraction) + '</span>';
      }
      const threshold = settings.rounding === 'norm1' ? 1e-2 : 1e-9;
      if (forceScientific || settings.rounding === 'sci' || absVal >= 1e10 || absVal < threshold) {
        const precision = settings.rounding === 'sci' ? settings.digits : 7;
        const [mantissa, exponent] = absVal.toExponential(precision - 1).split('e');
        const exp = Number(exponent);
        const mantissaStr = (settings.rounding === 'sci' ? mantissa : String(Number(mantissa))).replace('.', ',');
        const expStr = exp < 0 ? `−${Math.abs(exp)}` : `${exp}`;
        return `<span class="math-expr">${isNeg ? '−' : ''}${mantissaStr}<span class="math-op">×</span><span class="math-sci-ten">10<sup class="math-sup">${expStr}</sup></span></span>`;
      }

      const rounded = Number(absVal.toPrecision(10));
      return `<span class="math-expr">${isNeg ? '−' : ''}${formatPlainFrenchDecimal(rounded)}</span>`;
    }

    /* ============================================================================
       ARBRE DE JETONS 2D & NAVIGATION CURSEUR FLUIDE
       ============================================================================ */
    function insertTokensAtCursor(state, newTokens, cursorOffsetAfter = null) {
      rememberInput(state);
      state.tokens.splice(state.cursorPos, 0, ...newTokens);
      state.cursorPos += cursorOffsetAfter !== null ? cursorOffsetAfter : newTokens.length;
    }

    function extractLeftOperandRange(tokens, cursorPos) {
      if (cursorPos === 0) return null;
      const prev = tokens[cursorPos - 1];

      if (prev.t === 'frac_end' || prev.t === 'sqrt_end' || prev.t === 'nthroot_end' || prev.t === 'pow_end' || prev.t === 'sci_end') {
        const startType = prev.t.replace('_end', '_start');
        let depth = 0;
        for (let i = cursorPos - 1; i >= 0; i--) {
          if (tokens[i].t === prev.t) depth++;
          else if (tokens[i].t === startType) {
            depth--;
            if (depth === 0) return { start: i, end: cursorPos };
          }
        }
      }

      if (prev.t === 'char' && prev.v === ')') {
        let depth = 0;
        for (let i = cursorPos - 1; i >= 0; i--) {
          if (tokens[i].t === 'char' && tokens[i].v === ')') depth++;
          else if (tokens[i].t === 'char' && tokens[i].v === '(') {
            depth--;
            if (depth === 0) {
              if (i > 0 && tokens[i - 1].t === 'func') return { start: i - 1, end: cursorPos };
              return { start: i, end: cursorPos };
            }
          }
        }
      }

      if (prev.t === 'char' && /^[0-9,πe]$|^(Ans|Rép|x|y)$/.test(prev.v)) {
        let start = cursorPos - 1;
        while (start > 0 && tokens[start - 1].t === 'char' && /^[0-9,]$/.test(tokens[start - 1].v)) {
          start--;
        }
        return { start, end: cursorPos };
      }

      return null;
    }

    function moveCursorLeft(state) {
      if (state.cursorPos > 0) state.cursorPos--;
    }

    function moveCursorRight(state) {
      if (state.cursorPos < state.tokens.length) state.cursorPos++;
    }

    function moveCursorDown(state) {
      let depth = 0;
      for (let i = state.cursorPos; i < state.tokens.length; i++) {
        const tk = state.tokens[i];
        if (tk.t === 'frac_start' || tk.t === 'nthroot_start') depth++;
        else if (tk.t === 'frac_end' || tk.t === 'nthroot_end') {
          if (depth === 0) break;
          depth--;
        } else if ((tk.t === 'frac_mid' || tk.t === 'nthroot_mid') && depth === 0) {
          state.cursorPos = i + 1;
          return;
        }
      }
      moveCursorRight(state);
    }

    function moveCursorUp(state) {
      let depth = 0;
      for (let i = state.cursorPos - 1; i >= 0; i--) {
        const tk = state.tokens[i];
        if (tk.t === 'frac_end' || tk.t === 'nthroot_end') depth++;
        else if (tk.t === 'frac_start' || tk.t === 'nthroot_start') {
          if (depth === 0) break;
          depth--;
        } else if ((tk.t === 'frac_mid' || tk.t === 'nthroot_mid') && depth === 0) {
          state.cursorPos = i;
          return;
        }
      }
      moveCursorLeft(state);
    }

    function deleteAtCursor(state) {
      if (state.cursorPos === 0) return;
      const prev = state.tokens[state.cursorPos - 1];

      if (prev.t === 'frac_end' || prev.t === 'sqrt_end' || prev.t === 'pow_end' || prev.t === 'sci_end' || prev.t === 'nthroot_end') {
        state.cursorPos--;
        return;
      }
      if (prev.t === 'frac_mid' || prev.t === 'nthroot_mid') {
        state.cursorPos--;
        return;
      }
      if (prev.t === 'frac_start') {
        const endIdx = findMatchingEnd(state.tokens, state.cursorPos - 1, 'frac_start', 'frac_end');
        if (endIdx !== -1) {
          const inner = state.tokens.slice(state.cursorPos, endIdx).filter(x => x.t !== 'frac_mid');
          state.tokens.splice(state.cursorPos - 1, endIdx - (state.cursorPos - 1) + 1, ...inner);
          state.cursorPos--;
          return;
        }
      }
      if (prev.t === 'sqrt_start' || prev.t === 'pow_start' || prev.t === 'sci_start') {
        const endType = prev.t.replace('_start', '_end');
        const endIdx = findMatchingEnd(state.tokens, state.cursorPos - 1, prev.t, endType);
        if (endIdx !== -1) {
          const inner = state.tokens.slice(state.cursorPos, endIdx);
          state.tokens.splice(state.cursorPos - 1, endIdx - (state.cursorPos - 1) + 1, ...inner);
          state.cursorPos--;
          return;
        }
      }
      state.tokens.splice(state.cursorPos - 1, 1);
      state.cursorPos--;
    }

    function findMatchingEnd(tokens, startIdx, startType, endType) {
      let depth = 0;
      for (let i = startIdx; i < tokens.length; i++) {
        if (tokens[i].t === startType) depth++;
        else if (tokens[i].t === endType) {
          depth--;
          if (depth === 0) return i;
        }
      }
      return -1;
    }

    function findMatchingMid(tokens, startIdx, startType, midType, endType) {
      let depth = 0;
      for (let i = startIdx; i < tokens.length; i++) {
        if (tokens[i].t === startType) depth++;
        else if (tokens[i].t === endType) {
          depth--;
          if (depth === 0) return -1;
        } else if (tokens[i].t === midType && depth === 1) {
          return i;
        }
      }
      return -1;
    }

    /* ============================================================================
       RENDU HTML+SVG MATHÉMATIQUE 2D RÉCURSIF
       ============================================================================ */
    function renderTokensToMathHTML(tokens, cursorPos, isInsideSlot = false) {
      let html = '';
      let i = 0;

      while (i <= tokens.length) {
        if (i === cursorPos) html += `<span class="lcd-cursor"></span>`;
        if (i === tokens.length) break;

        const tk = tokens[i];

        if (tk.t === 'char') {
          html += `<span>${escapeHtml(tk.v)}</span>`;
          i++;
        } else if (tk.t === 'op') {
          html += `<span class="math-op">${escapeHtml(tk.v)}</span>`;
          i++;
        } else if (tk.t === 'func') {
          html += `<span>${escapeHtml(tk.v)}</span>`;
          i++;
        } else if (tk.t === 'frac_start') {
          const midIdx = findMatchingMid(tokens, i, 'frac_start', 'frac_mid', 'frac_end');
          const endIdx = findMatchingEnd(tokens, i, 'frac_start', 'frac_end');
          if (midIdx !== -1 && endIdx !== -1) {
            const numTokens = tokens.slice(i + 1, midIdx);
            const denTokens = tokens.slice(midIdx + 1, endIdx);
            const numCursor = (cursorPos > i && cursorPos <= midIdx) ? (cursorPos - (i + 1)) : -1;
            const denCursor = (cursorPos > midIdx && cursorPos <= endIdx) ? (cursorPos - (midIdx + 1)) : -1;
            const isStructActive = numCursor !== -1 || denCursor !== -1;

            const numHTML = numTokens.length > 0
              ? renderTokensToMathHTML(numTokens, numCursor, true)
              : (numCursor === 0 ? `<span class="math-slot-active"></span>` : `<span class="math-slot-empty"></span>`);

            const denHTML = denTokens.length > 0
              ? renderTokensToMathHTML(denTokens, denCursor, true)
              : (denCursor === 0 ? `<span class="math-slot-active"></span>` : `<span class="math-slot-empty"></span>`);

            html += `<span class="math-frac ${isStructActive ? 'active-struct' : ''}"><span class="math-frac-num">${numHTML}</span><span class="math-frac-den">${denHTML}</span></span>`;
            i = endIdx + 1;
            continue;
          }
          i++;
        } else if (tk.t === 'sqrt_start') {
          const endIdx = findMatchingEnd(tokens, i, 'sqrt_start', 'sqrt_end');
          if (endIdx !== -1) {
            const innerTokens = tokens.slice(i + 1, endIdx);
            const innerCursor = (cursorPos > i && cursorPos <= endIdx) ? (cursorPos - (i + 1)) : -1;
            const isStructActive = innerCursor !== -1;
            const innerHTML = innerTokens.length > 0
              ? renderTokensToMathHTML(innerTokens, innerCursor, true)
              : (innerCursor === 0 ? `<span class="math-slot-active"></span>` : `<span class="math-slot-empty"></span>`);

            html += `
              <span class="math-sqrt ${isStructActive ? 'active-struct' : ''}">
                <span class="math-sqrt-sign">
                  <svg viewBox="0 0 10 20" preserveAspectRatio="none">
                    <polyline points="0.5,11 3.2,11 5.5,19 9.5,1" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>
                  </svg>
                </span>
                <span class="math-sqrt-body">${innerHTML}</span>
              </span>`;
            i = endIdx + 1;
            continue;
          }
          i++;
        } else if (tk.t === 'nthroot_start') {
          const midIdx = findMatchingMid(tokens, i, 'nthroot_start', 'nthroot_mid', 'nthroot_end');
          const endIdx = findMatchingEnd(tokens, i, 'nthroot_start', 'nthroot_end');
          if (midIdx !== -1 && endIdx !== -1) {
            const idxTokens = tokens.slice(i + 1, midIdx);
            const bodyTokens = tokens.slice(midIdx + 1, endIdx);
            const idxCursor = (cursorPos > i && cursorPos <= midIdx) ? (cursorPos - (i + 1)) : -1;
            const bodyCursor = (cursorPos > midIdx && cursorPos <= endIdx) ? (cursorPos - (midIdx + 1)) : -1;
            const isStructActive = idxCursor !== -1 || bodyCursor !== -1;

            const idxHTML = idxTokens.length > 0
              ? renderTokensToMathHTML(idxTokens, idxCursor, true)
              : (idxCursor === 0 ? `<span class="math-slot-active"></span>` : `<span class="math-slot-empty"></span>`);

            const bodyHTML = bodyTokens.length > 0
              ? renderTokensToMathHTML(bodyTokens, bodyCursor, true)
              : (bodyCursor === 0 ? `<span class="math-slot-active"></span>` : `<span class="math-slot-empty"></span>`);

            html += `
              <span class="math-nth-index">${idxHTML}</span>
              <span class="math-sqrt ${isStructActive ? 'active-struct' : ''}">
                <span class="math-sqrt-sign">
                  <svg viewBox="0 0 10 20" preserveAspectRatio="none">
                    <polyline points="0.5,11 3.2,11 5.5,19 9.5,1" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/>
                  </svg>
                </span>
                <span class="math-sqrt-body">${bodyHTML}</span>
              </span>`;
            i = endIdx + 1;
            continue;
          }
          i++;
        } else if (tk.t === 'pow_start') {
          const endIdx = findMatchingEnd(tokens, i, 'pow_start', 'pow_end');
          if (endIdx !== -1) {
            const innerTokens = tokens.slice(i + 1, endIdx);
            const innerCursor = (cursorPos > i && cursorPos <= endIdx) ? (cursorPos - (i + 1)) : -1;
            const isStructActive = innerCursor !== -1;
            const innerHTML = innerTokens.length > 0
              ? renderTokensToMathHTML(innerTokens, innerCursor, true)
              : (innerCursor === 0 ? `<span class="math-slot-active"></span>` : `<span class="math-slot-empty"></span>`);

            html += `<sup class="math-sup ${isStructActive ? 'active-struct' : ''}">${innerHTML}</sup>`;
            i = endIdx + 1;
            continue;
          }
          i++;
        } else if (tk.t === 'sci_start') {
          const endIdx = findMatchingEnd(tokens, i, 'sci_start', 'sci_end');
          if (endIdx !== -1) {
            const innerTokens = tokens.slice(i + 1, endIdx);
            const innerCursor = (cursorPos > i && cursorPos <= endIdx) ? (cursorPos - (i + 1)) : -1;
            const isStructActive = innerCursor !== -1;
            const innerHTML = innerTokens.length > 0
              ? renderTokensToMathHTML(innerTokens, innerCursor, true)
              : (innerCursor === 0 ? `<span class="math-slot-active"></span>` : `<span class="math-slot-empty"></span>`);

            html += `<span class="math-sci-ten"><span class="math-op">×</span>10<sup class="math-sup ${isStructActive ? 'active-struct' : ''}">${innerHTML}</sup></span>`;
            i = endIdx + 1;
            continue;
          }
          i++;
        } else {
          i++;
        }
      }

      return isInsideSlot ? html : `<span class="math-expr">${html}</span>`;
    }

    function escapeHtml(s) {
      return String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
    }

    /* ============================================================================
       MOTEUR MATHÉMATIQUE EXACT & APPROCHÉ
       ============================================================================ */
    function simplifyRadical(value) {
      const [out, inside] = moteur.radical(value);
      return out === undefined ? null : { out, inside };
    }

    function primeFactorization(value) {
      const parts = moteur.facteurs(value);
      if (!parts.length) return null;
      const factors = [];
      for (let i = 0; i < parts.length; i += 2) {
        factors.push({ prime: parts[i], exp: parts[i + 1] });
      }
      return factors;
    }

    function getDivisorsList(value) {
      const divisors = moteur.diviseurs(value);
      return divisors.length ? divisors : null;
    }

    function tokensToEvalString(tokens, state) {
      let out = '';
      let i = 0;
      while (i < tokens.length) {
        const tk = tokens[i];
        if (tk.t === 'char') {
          if (tk.v === ',') out += '.';
          else if (tk.v === ';') out += ',';
          else if (tk.v === 'π') out += '(pi)';
          else if (tk.v === 'e') out += '(e)';
          else if (tk.v === 'Ans' || tk.v === 'Rép') out += `(${state.ans})`;
          else if (tk.v === 'Pré-Rép') out += '(' + state.previousAns + ')';
          else if (tk.v === 'M') out += `(${state.memoryM ?? 0})`;
          else if (state.vars && Object.prototype.hasOwnProperty.call(state.vars, tk.v)) out += `(${state.vars[tk.v]})`;
          else if (tk.v === 'Ran#') out += 'random()';
          else if (tk.v === '−') out += '-';
          else if (tk.v === '%') out += '/100';
          else out += tk.v;
          i++;
        } else if (tk.t === 'op') {
          if (tk.v === '+') out += '+';
          else if (tk.v === '−') out += '-';
          else if (tk.v === '×') out += '*';
          else if (tk.v === '÷') out += '/';
          i++;
        } else if (tk.t === 'func') {
          out += tk.v;
          i++;
        } else if (tk.t === 'frac_start') {
          const midIdx = findMatchingMid(tokens, i, 'frac_start', 'frac_mid', 'frac_end');
          const endIdx = findMatchingEnd(tokens, i, 'frac_start', 'frac_end');
          const numStr = tokensToEvalString(tokens.slice(i + 1, midIdx), state) || '0';
          const denStr = tokensToEvalString(tokens.slice(midIdx + 1, endIdx), state) || '1';
          out += `((${numStr})/(${denStr}))`;
          i = endIdx + 1;
        } else if (tk.t === 'sqrt_start') {
          const endIdx = findMatchingEnd(tokens, i, 'sqrt_start', 'sqrt_end');
          const innerStr = tokensToEvalString(tokens.slice(i + 1, endIdx), state) || '0';
          out += `sqrt(${innerStr})`;
          i = endIdx + 1;
        } else if (tk.t === 'nthroot_start') {
          const midIdx = findMatchingMid(tokens, i, 'nthroot_start', 'nthroot_mid', 'nthroot_end');
          const endIdx = findMatchingEnd(tokens, i, 'nthroot_start', 'nthroot_end');
          const idxStr = tokensToEvalString(tokens.slice(i + 1, midIdx), state) || '2';
          const bodyStr = tokensToEvalString(tokens.slice(midIdx + 1, endIdx), state) || '0';
          out += `pow((${bodyStr}), 1/(${idxStr}))`;
          i = endIdx + 1;
        } else if (tk.t === 'pow_start') {
          const endIdx = findMatchingEnd(tokens, i, 'pow_start', 'pow_end');
          const expStr = tokensToEvalString(tokens.slice(i + 1, endIdx), state) || '1';
          out += `**(${expStr})`;
          i = endIdx + 1;
        } else if (tk.t === 'sci_start') {
          const endIdx = findMatchingEnd(tokens, i, 'sci_start', 'sci_end');
          const expStr = tokensToEvalString(tokens.slice(i + 1, endIdx), state) || '0';
          out += `*(10**(${expStr}))`;
          i = endIdx + 1;
        } else {
          i++;
        }
      }
      return out;
    }

    function fractionForDisplay(value) {
      const [num, den] = moteur.fraction(value);
      return num === undefined ? null : { num, den };
    }

    function enteredFraction(expression) {
      const integerDivision = expression.match(/^([+-]?\d+)\/([+-]?\d+)$/) ??
        expression.match(/^\(\(([+-]?\d+)\)\/\(([+-]?\d+)\)\)$/);
      if (!integerDivision) return null;
      const num = Number(integerDivision[1]);
      const den = Number(integerDivision[2]);
      if (!Number.isSafeInteger(num) || !Number.isSafeInteger(den) || den === 0) return null;
      return { num: den < 0 ? -num : num, den: Math.abs(den) };
    }

    function evalMathExpression(expression, angleMode, state = calculatorState) {
      const openCount = (expression.match(/\(/g) || []).length;
      const closeCount = (expression.match(/\)/g) || []).length;
      const complete = expression + ')'.repeat(Math.max(0, openCount - closeCount));
      return moteur.evaluer(expandClassWizFunctions(complete, state), angleMode);
    }

    function evaluateCalculator(state) {
      if (state.tokens.length === 0) return;

      const equality = state.tokens.findIndex(token => token.t === 'char' && token.v === '=');
      if (equality !== -1) {
        try {
          const lhs = evalMathExpression(tokensToEvalString(state.tokens.slice(0, equality), state), state.angleMode);
          const rhs = evalMathExpression(tokensToEvalString(state.tokens.slice(equality + 1), state), state.angleMode);
          const tolerance = 1e-10 * Math.max(Math.abs(lhs), Math.abs(rhs), 1);
          state.lastResult = state.verify && Number.isFinite(lhs) && Number.isFinite(rhs)
            ? { type: 'verify', correct: Math.abs(lhs - rhs) <= tolerance }
            : { type: 'error', text: state.verify ? 'Erreur Math' : 'Activer Vérification' };
        } catch {
          state.lastResult = { type: 'error', text: 'Erreur Syntaxe' };
        }
        state.lastExactResult = null;
        return;
      }
      const euclidIdx = state.tokens.findIndex(tk => tk.t === 'op' && tk.v === '├');
      if (euclidIdx !== -1) {
        try {
          const leftTokens = state.tokens.slice(0, euclidIdx);
          const rightTokens = state.tokens.slice(euclidIdx + 1);
          const a = evalMathExpression(tokensToEvalString(leftTokens, state), state.angleMode);
          const b = evalMathExpression(tokensToEvalString(rightTokens, state), state.angleMode);
          const [q, r] = moteur.divisionEuclidienne(a, b);
          if (q === undefined) {
            state.lastResult = { type: 'error', text: 'Erreur Domaine' };
            state.lastExactResult = null;
          } else {
            state.lastResult = { type: 'euclid', q, r };
            state.lastExactResult = null;
            state.previousAns = state.ans;
            state.ans = q;
          }
        } catch {
          state.lastResult = { type: 'error', text: 'Erreur Syntaxe' };
          state.lastExactResult = null;
        }
        return;
      }

      try {
        const evalStr = tokensToEvalString(state.tokens, state);
        const numericVal = evalMathExpression(evalStr, state.angleMode);

        if (!Number.isFinite(numericVal) || Number.isNaN(numericVal)) {
          state.lastResult = { type: 'error', text: 'Erreur Math' };
          state.lastExactResult = null;
          return;
        }

        state.displayFormat = 'standard';

        let exact = null;
        const usesRandom = state.tokens.some(tk => tk.v === 'Ran#' || tk.v === 'RanInt');

        if (!usesRandom && state.tokens.length >= 2 && state.tokens[0].t === 'sqrt_start' && state.tokens[state.tokens.length - 1].t === 'sqrt_end') {
          const endIdx = findMatchingEnd(state.tokens, 0, 'sqrt_start', 'sqrt_end');
          if (endIdx === state.tokens.length - 1) {
            const radicand = evalMathExpression(tokensToEvalString(state.tokens.slice(1, endIdx), state), state.angleMode);
            const simp = simplifyRadical(radicand);
            if (simp && simp.inside > 1 && simp.out > 1) {
              exact = { type: 'radical', out: simp.out, inside: simp.inside, approx: numericVal };
            }
          }
        }

        if (!usesRandom && !exact && state.tokens.some(tk => tk.t === 'char' && tk.v === 'π')) {
          const ratioPi = numericVal / Math.PI;
          const fracPi = fractionForDisplay(ratioPi);
          if (fracPi && fracPi.num !== 0 && fracPi.den <= 36) {
            exact = { type: 'pi_frac', num: fracPi.num, den: fracPi.den, approx: numericVal };
          }
        }

        const decimalOnly = state.tokens.some(tk =>
          tk.t === 'func' || tk.t === 'sqrt_start' || tk.t === 'nthroot_start' || tk.v === 'π' || tk.v === 'e'
        );
        if (!usesRandom && !exact && !decimalOnly) {
          const frac = (state.simplify === 'manual' ? enteredFraction(evalStr) : null) ?? fractionForDisplay(numericVal);
          if (frac && frac.den > 1) {
            exact = { type: 'fraction', num: frac.num, den: frac.den, approx: numericVal };
          }
        }

        state.previousAns = state.ans;
        state.ans = numericVal;
        state.lastExactResult = exact;
        state.lastResult = exact || { type: 'number', value: numericVal };
      } catch {
        state.lastResult = { type: 'error', text: 'Erreur Syntaxe' };
        state.lastExactResult = null;
      }
    }

    function applyPrimeDecomposition(state) {
      let targetVal = getNumericValueFromResult(state);
      if (state.tokens.length > 0 && (!state.lastResult || state.lastResult.value === 0)) {
        try {
          targetVal = evalMathExpression(tokensToEvalString(state.tokens, state), state.angleMode);
        } catch {
          targetVal = state.ans;
        }
      }

      const factors = primeFactorization(targetVal);
      if (!factors) {
        state.lastResult = { type: 'error', text: 'Entier ≥ 2 requis' };
        return;
      }
      state.lastResult = { type: 'decomp', factors, value: Math.round(targetVal) };
    }

    function renderResultHTML(state) {
      const res = state.lastResult;
      if (res?.type === 'verify') return '<span class="lcd-verdict">' + (res.correct ? '✓ Vrai' : '× Faux') + '</span>';
      if (!res) return `<span class="math-expr">0</span>`;
      if (res.type === 'error') return `<span class="math-expr" style="font-size:12px;">${escapeHtml(res.text)}</span>`;
      if (res.type === 'euclid') {
        return `<span class="math-euclid"><span><span class="math-euclid-tag">Q=</span>${formatPlainFrenchDecimal(res.q)}</span><span style="opacity:0.45;">;</span><span><span class="math-euclid-tag">R=</span>${formatPlainFrenchDecimal(res.r)}</span></span>`;
      }
      if (res.type === 'fraction') {
        const sign = res.num < 0 ? '−' : '';
        return `<span class="math-expr">${sign}<span class="math-frac" style="font-size:0.86em;"><span class="math-frac-num">${formatPlainFrenchDecimal(Math.abs(res.num))}</span><span class="math-frac-den">${formatPlainFrenchDecimal(res.den)}</span></span></span>`;
      }
      if (res.type === 'mixed_fraction') {
        const sign = res.sign < 0 ? '−' : '';
        return `<span class="math-expr"><span>${sign}${formatPlainFrenchDecimal(res.whole)}</span><span class="math-frac" style="font-size:0.82em;margin-left:3px;"><span class="math-frac-num">${formatPlainFrenchDecimal(res.num)}</span><span class="math-frac-den">${formatPlainFrenchDecimal(res.den)}</span></span></span>`;
      }
      if (res.type === 'pi_frac') {
        const sign = res.num < 0 ? '−' : '';
        const absN = Math.abs(res.num);
        const top = `${absN === 1 ? '' : absN}π`;
        if (res.den === 1) return `<span class="math-expr">${sign}${top}</span>`;
        return `<span class="math-expr">${sign}<span class="math-frac" style="font-size:0.86em;"><span class="math-frac-num">${top}</span><span class="math-frac-den">${res.den}</span></span></span>`;
      }
      if (res.type === 'radical') {
        return `<span class="math-expr"><span>${res.out}</span><span class="math-sqrt"><span class="math-sqrt-sign"><svg viewBox="0 0 10 20" preserveAspectRatio="none"><polyline points="0.5,11 3.2,11 5.5,19 9.5,1" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round"/></svg></span><span class="math-sqrt-body">${res.inside}</span></span></span>`;
      }
      if (res.type === 'decomp') {
        const parts = res.factors.map(f => f.exp === 1 ? `<span>${f.prime}</span>` : `<span>${f.prime}<sup class="math-sup">${f.exp}</sup></span>`);
        return `<span class="math-expr" style="font-size:13.5px;">${parts.join('<span class="math-op">×</span>')}</span>`;
      }
      if (res.type === 'divisors') {
        const preview = res.list.slice(0, 7).join(';') + (res.list.length > 7 ? ';…' : '');
        return `<span class="math-expr" style="font-size:11px;">{${preview}}</span>`;
      }
      if (res.type === 'dms') {
        return `<span class="math-expr" style="font-size:13px;">${res.negative ? '−' : ''}${res.deg}° ${res.min}’ ${formatPlainFrenchDecimal(res.sec)}”</span>`;
      }
      if (res.type === 'sci_forced') return formatFrenchNumberHTML(res.value, true);
      return formatFrenchNumberHTML(res.value, false);
    }

    /* ============================================================================
       GESTION DES TOUCHES ET MENUS LCD
       ============================================================================ */
    function pressKey(keyId) {
      const state = calculatorState;
      if (keyId === 'on') {
        state.powered = true;
        state.appMode = 'Calculs';
        closeLcdMenu(state);
        executeSemanticAction(state, { type: 'clear' });
        state.standardResult = null;
      } else if (!state.powered) {
        return;
      } else if (keyId === 'ac' && state.shift) {
        state.powered = false;
        state.shift = false;
        closeLcdMenu(state);
      } else if (['accueil', 'config', 'catalog', 'outils', 'var', 'fx', 'format'].includes(keyId)) {
        const open = {
          accueil: openClassWizHome, config: openClassWizSettings, catalog: openClassWizCatalog,
          outils: openClassWizTools, var: openClassWizVariables, fx: openClassWizFunctions, format: openClassWizFormat,
        }[keyId];
        if (['var', 'fx', 'format'].includes(keyId) && state.appMode !== 'Calculs') return;
        open(state);
        state.shift = false;
      } else if (state.activeMenu) {
        handleMenuKey(state, keyId);
      } else if (keyId === 'seconde') {
        state.shift = !state.shift;
      } else if (state.appMode === 'EXTRA') {
        handleExtraAppKey(state, keyId);
      } else if (state.appMode === 'SHEET') {
        handleSheetKey(state, keyId);
      } else if (keyId === 'left' || keyId === 'right' || keyId === 'up' || keyId === 'down') {
        if (keyId === 'left') moveCursorLeft(state);
        if (keyId === 'right') moveCursorRight(state);
        if (keyId === 'up') {
          if (state.standardResult && state.history.length && state.cursorPos === state.tokens.length) openCalculationHistory(state);
          else moveCursorUp(state);
        }
        if (keyId === 'down') moveCursorDown(state);
      } else {
        const action = resolveKeyAction(keyId, state.shift);
        const approximate = state.shift && action?.type === 'eval';
        state.shift = false;
        if (['delete', 'clear'].includes(action?.type)) rememberInput(state);
        executeSemanticAction(state, action);
        if (action?.type === 'eval' && state.tokens.length) {
          state.standardResult = state.lastResult;
          if (!['error', 'verify'].includes(state.lastResult.type)) {
            if ((approximate || state.settings.io.endsWith('decimal')) && state.lastResult.type !== 'euclid') {
              applyDisplayFormatMode(state, 'decimal');
            }
            state.history.push({ tokens: structuredClone(state.tokens), result: state.lastResult,
              exact: state.lastExactResult, standard: state.standardResult, value: getNumericValueFromResult(state) });
            if (state.history.length > 30) state.history.shift();
          }
        } else if (action && !['dms', 'simp', 'decomp', 'divisors'].includes(action.type)) {
          state.standardResult = null;
        }
      }
      renderCalculator();
    }

    function rememberInput(state) {
      state.lastEdit = { tokens: structuredClone(state.tokens), cursorPos: state.cursorPos };
    }

    function handleSheetKey(state, keyId) {
      const ref = SHEET_COLS[state.sheetCol] + state.sheetRow;
      if (keyId === 'retour' || keyId === 'ac') {
        if (state.sheetEditing) state.sheetEditing = false;
        else state.appMode = 'Calculs';
        return;
      }
      if (['ok', 'exe', 'enter'].includes(keyId)) {
        if (state.sheetEditing) {
          state.sheet[ref] = state.sheetBuffer;
          state.sheetEditing = false;
          state.sheetRow = Math.min(SHEET_ROWS, state.sheetRow + 1);
        } else {
          state.sheetEditing = true;
          state.sheetBuffer = state.sheet[ref] ?? '';
        }
        return;
      }
      if (keyId === 'suppr') {
        if (state.sheetEditing) state.sheetBuffer = state.sheetBuffer.slice(0, -1);
        else delete state.sheet[ref];
        return;
      }
      if (!state.sheetEditing) {
        const row = { up: -1, down: 1, pageup: -4, pagedown: 4 }[keyId];
        const col = { left: -1, right: 1 }[keyId];
        if (row) state.sheetRow = Math.max(1, Math.min(SHEET_ROWS, state.sheetRow + row));
        if (col) state.sheetCol = Math.max(0, Math.min(SHEET_COLS.length - 1, state.sheetCol + col));
        if (row || col) return;
      }
      const shifted = state.shift;
      state.shift = false;
      const letters = { '4': 'A', '5': 'B', '6': 'C', '1': 'D', '2': 'E' };
      const char = shifted && letters[keyId] ? letters[keyId] : /^[0-9]$/.test(keyId) ? keyId : {
        comma: '.', add: '+', sub: '-', mul: '*', div: '/', semi: ':',
        eq: '=', lparen: shifted ? '=' : '(', rparen: ')',
      }[keyId];
      if (char === undefined) return;
      if (!state.sheetEditing) {
        state.sheetEditing = true;
        state.sheetBuffer = '';
      }
      if (state.sheetBuffer.length < 240) state.sheetBuffer += char;
    }

    function resolveKeyAction(keyId, isShift, isAlpha = false) {
      // Lettres ALPHA (A, B, C, D, E, F, M, x, y, z) sur les touches sérigraphiées
      if (isAlpha) {
        const alphaMap = {
          simp: 'A', euclid: 'B', frac: 'C', sin: 'D', cos: 'E', tan: 'F',
          '4': 'A', '5': 'B', '6': 'C', '1': 'D', '2': 'E', '3': 'F',
          '0': 'x', comma: 'y', sci: 'z', mplus: 'M'
        };
        if (alphaMap[keyId]) return { type: 'char', v: alphaMap[keyId] };
      }

      if (/^[0-9]$/.test(keyId)) {
        if (isShift && keyId === '7') return { type: 'char', v: 'π' };
        if (isShift && keyId === '4') return { type: 'char', v: 'A' };
        if (isShift && keyId === '5') return { type: 'char', v: 'B' };
        if (isShift && keyId === '6') return { type: 'char', v: 'C' };
        if (isShift && keyId === '1') return { type: 'char', v: 'D' };
        if (isShift && keyId === '2') return { type: 'char', v: 'E' };
        if (isShift && keyId === '3') return { type: 'char', v: 'F' };
        if (isShift && keyId === '0') return { type: 'char', v: 'x' };
        return { type: 'char', v: keyId };
      }
      if (keyId === 'comma') {
        return { type: 'char', v: isShift ? 'y' : ',' };
      }
      if (keyId === 'semi') return { type: 'char', v: ';' };
      if (keyId === 'neg') {
        return { type: 'char', v: '−' };
      }
      if (keyId === 'eq') return { type: 'char', v: '=' };
      if (keyId === 'lparen') {
        return { type: 'char', v: isShift ? '=' : '(' };
      }
      if (keyId === 'rparen') {
        return { type: 'char', v: ')' };
      }
      if (keyId === 'x') {
        return { type: 'char', v: 'x' };
      }
      if (keyId === 'y') {
        return { type: 'char', v: 'y' };
      }
      if (keyId === 'calc') {
        return { type: 'eval' };
      }
      if (keyId === 'pi') {
        return { type: 'char', v: 'π' };
      }
      if (keyId === 'pct') {
        return { type: 'char', v: '%' };
      }
      if (keyId === 'dms') return { type: 'dms' };
      if (keyId === 'rep') {
        if (isShift) return { type: 'simp' };
        return { type: 'char', v: 'Rép' };
      }

      if (keyId === 'add') {
        if (isShift) return { type: 'dms' };
        return { type: 'op', v: '+' };
      }
      if (keyId === 'sub') {
        if (isShift) return { type: 'char', v: '−' };
        return { type: 'op', v: '−' };
      }
      if (keyId === 'mul') {
        if (isShift) return { type: 'char', v: 'Rép' };
        return { type: 'op', v: '×' };
      }
      if (keyId === 'div') {
        if (isShift) return { type: 'op', v: '├' };
        return { type: 'op', v: '÷' };
      }
      if (keyId === 'euclid') {
        return { type: 'op', v: '├' };
      }

      if (keyId === 'frac') {
        return { type: 'frac' };
      }

      if (keyId === 'sq') {
        return { type: 'pow_fixed', exp: '2' };
      }
      if (keyId === 'cube') {
        return { type: 'pow_fixed', exp: '3' };
      }
      if (keyId === 'pow') {
        if (isShift) return { type: 'nthroot' };
        return { type: 'pow' };
      }
      if (keyId === 'sqrt') {
        if (isShift) return { type: 'nthroot' };
        return { type: 'sqrt' };
      }
      if (keyId === 'sci') {
        return isShift ? { type: 'char', v: 'z' } : { type: 'sci' };
      }

      if (keyId === 'sin') return { type: 'func', v: isShift ? 'arcsin' : 'sin' };
      if (keyId === 'cos') return { type: 'func', v: isShift ? 'arccos' : 'cos' };
      if (keyId === 'tan') return { type: 'func', v: isShift ? 'arctan' : 'tan' };
      if (keyId === 'log') return isShift ? { type: 'ten_pow' } : { type: 'func', v: 'log' };
      if (keyId === 'ln') return isShift ? { type: 'e_pow' } : { type: 'func', v: 'ln' };
      if (keyId === 'exp') return isShift ? { type: 'func', v: 'ln' } : { type: 'e_pow' };

      if (keyId === 'sto') return isShift ? { type: 'rcl_m' } : { type: 'sto_m' };
      if (keyId === 'rcl') return isShift ? { type: 'sto_m' } : { type: 'rcl_m' };
      if (keyId === 'mplus') return isShift ? { type: 'm_sub' } : { type: 'm_add' };

      if (keyId === 'simp') {
        return { type: 'simp' };
      }
      if (keyId === 'toggle' || keyId === 'sd') return { type: 'toggle' };
      if (keyId === 'enter' || keyId === 'exe' || keyId === 'ok') return { type: 'eval' };
      if (keyId === 'suppr') return { type: 'delete' };
      if (keyId === 'annul' || keyId === 'ac' || keyId === 'on') return { type: 'clear' };

      return null;
    }

    function executeSemanticAction(state, action) {
      if (!action) return;

      if (action.type === 'char') {
        insertTokensAtCursor(state, [{ t: 'char', v: action.v }]);
      } else if (action.type === 'op') {
        insertTokensAtCursor(state, [{ t: 'op', v: action.v }]);
      } else if (action.type === 'func') {
        insertTokensAtCursor(state, [{ t: 'func', v: action.v }, { t: 'char', v: '(' }]);
      } else if (action.type === 'ten_pow') {
        insertTokensAtCursor(state, [{ t: 'char', v: '1' }, { t: 'char', v: '0' }, { t: 'pow_start' }, { t: 'pow_end' }], 3);
      } else if (action.type === 'e_pow') {
        insertTokensAtCursor(state, [{ t: 'char', v: 'e' }, { t: 'pow_start' }, { t: 'pow_end' }], 2);
      } else if (action.type === 'frac') {
        const leftRange = extractLeftOperandRange(state.tokens, state.cursorPos);
        if (leftRange) {
          rememberInput(state);
          const numTokens = state.tokens.slice(leftRange.start, leftRange.end);
          state.tokens.splice(leftRange.start, numTokens.length, { t: 'frac_start' }, ...numTokens, { t: 'frac_mid' }, { t: 'frac_end' });
          state.cursorPos = leftRange.start + 1 + numTokens.length + 1;
        } else {
          insertTokensAtCursor(state, [{ t: 'frac_start' }, { t: 'frac_mid' }, { t: 'frac_end' }], 1);
        }
      } else if (action.type === 'sqrt') {
        insertTokensAtCursor(state, [{ t: 'sqrt_start' }, { t: 'sqrt_end' }], 1);
      } else if (action.type === 'nthroot') {
        insertTokensAtCursor(state, [{ t: 'nthroot_start' }, { t: 'nthroot_mid' }, { t: 'nthroot_end' }], 1);
      } else if (action.type === 'nthroot_fixed') {
        insertTokensAtCursor(state, [{ t: 'nthroot_start' }, { t: 'char', v: action.idx }, { t: 'nthroot_mid' }, { t: 'nthroot_end' }], 3);
      } else if (action.type === 'pow') {
        insertTokensAtCursor(state, [{ t: 'pow_start' }, { t: 'pow_end' }], 1);
      } else if (action.type === 'pow_fixed') {
        insertTokensAtCursor(state, [{ t: 'pow_start' }, { t: 'char', v: action.exp }, { t: 'pow_end' }], 3);
      } else if (action.type === 'sci') {
        insertTokensAtCursor(state, [{ t: 'sci_start' }, { t: 'sci_end' }], 1);
      } else if (action.type === 'simp') {
        const simplify = state.simplify;
        state.simplify = 'auto';
        evaluateCalculator(state);
        state.simplify = simplify;
        state.standardResult = state.lastResult;
      } else if (action.type === 'decomp') {
        applyPrimeDecomposition(state);
      } else if (action.type === 'divisors') {
        let targetVal = getNumericValueFromResult(state);
        if (state.tokens.length > 0 && (!state.lastResult || state.lastResult.value === 0)) {
          try { targetVal = evalMathExpression(tokensToEvalString(state.tokens, state), state.angleMode); } catch { targetVal = state.ans; }
        }
        const list = getDivisorsList(targetVal);
        state.lastResult = list ? { type: 'divisors', list, value: Math.round(targetVal) } : { type: 'error', text: 'Entier ≥ 1 requis' };
      } else if (action.type === 'dms') {
        applyDisplayFormatMode(state, 'dms');
      } else if (action.type === 'to_percent') {
        const val = getNumericValueFromResult(state);
        if (val !== null && Number.isFinite(val)) {
          state.lastResult = { type: 'number', value: val * 100 };
        }
      } else if (action.type === 'sci_format') {
        applyDisplayFormatMode(state, 'sci');
      } else if (action.type === 'norm_format') {
        applyDisplayFormatMode(state, 'standard');
      } else if (action.type === 'sto_m') {
        if (state.tokens.length > 0) evaluateCalculator(state);
        state.memoryM = getNumericValueFromResult(state) ?? 0;
      } else if (action.type === 'rcl_m') {
        insertTokensAtCursor(state, [{ t: 'char', v: 'M' }]);
      } else if (action.type === 'm_add') {
        if (state.tokens.length > 0) evaluateCalculator(state);
        state.memoryM = (state.memoryM ?? 0) + (getNumericValueFromResult(state) ?? 0);
      } else if (action.type === 'm_sub') {
        if (state.tokens.length > 0) evaluateCalculator(state);
        state.memoryM = (state.memoryM ?? 0) - (getNumericValueFromResult(state) ?? 0);
      } else if (action.type === 'toggle') {
        cycleFormatOnStandardModels(state);
      } else if (action.type === 'eval') {
        evaluateCalculator(state);
      } else if (action.type === 'delete') {
        deleteAtCursor(state);
      } else if (action.type === 'clear') {
        state.tokens = [];
        state.cursorPos = 0;
        state.lastResult = { type: 'number', value: 0 };
        state.lastExactResult = null;
        state.displayFormat = 'standard';
      }
    }

    function linearTokenText(tokens) {
      const structures = {
        frac_start: '(', frac_mid: ')/(', frac_end: ')',
        sqrt_start: '√(', sqrt_end: ')', nthroot_start: 'racine(', nthroot_mid: ';', nthroot_end: ')',
        pow_start: '^(', pow_end: ')', sci_start: '×10^(', sci_end: ')',
      };
      return tokens.map(token => token.v ?? structures[token.t] ?? '').join('');
    }

    function renderClassWizMenu(menu) {
      const grid = menu.layout === 'apps';
      const size = grid ? 6 : 4;
      const page = Math.floor(menu.selectedIndex / size);
      const pages = Math.ceil(menu.items.length / size);
      const start = page * size;
      const items = menu.items.slice(start, start + size).map((item, index) => {
        const pos = start + index;
        const selected = pos === menu.selectedIndex;
        const detail = item.detail || (item.items ? '›' : '');
        return '<button type="button" class="lcd-menu-item' + (selected ? ' selected' : '') +
          '" aria-current="' + selected + '" onclick="selectMenuItem(' + pos + ', event)"><span>' +
          escapeHtml(item.label) + '</span><span class="lcd-value">' + escapeHtml(detail) + '</span></button>';
      }).join('');
      const back = menu.parent ? '<button type="button" class="lcd-back" onclick="pressKey(\'retour\')" aria-label="Retour">‹</button>' : '';
      const pagination = pages > 1 ? '<small>' + (page + 1) + '/' + pages + '</small>' : '';
      return '<div class="lcd-menu-header"><span>' + back + escapeHtml(menu.title) + '</span>' + pagination +
        '</div><div class="' + (grid ? 'lcd-app-grid' : 'lcd-menu-list') + '">' + items + '</div>';
    }

    function renderClassWizSheet(state) {
      const activeRef = SHEET_COLS[state.sheetCol] + state.sheetRow;
      const cell = state.sheetEditing ? state.sheetBuffer + '▏' : (state.sheet[activeRef] ?? '');
      const startRow = Math.max(1, Math.min(SHEET_ROWS - 3, state.sheetRow - 1));
      const startCol = Math.min(Math.max(0, state.sheetCol - 1), SHEET_COLS.length - 3);
      const columns = SHEET_COLS.slice(startCol, startCol + 3);
      const values = new Map();
      const heads = columns.map(col => '<th>' + col + '</th>').join('');
      const rows = Array.from({ length: 4 }, (_, index) => {
        const row = startRow + index;
        const cells = columns.map((col, i) => {
          const colIndex = startCol + i;
          const value = evalSheetCell(state, col + row, new Set(), values);
          const display = typeof value === 'number' ? formatSignedFrench(value) : escapeHtml(String(value));
          const active = state.sheetRow === row && state.sheetCol === colIndex;
          return '<td class="' + (active ? 'active-cell' : '') + '" onclick="selectSheetCell(' + row + ',' +
            colIndex + ',event)">' + display + '</td>';
        }).join('');
        return '<tr><td class="idx-cell">' + row + '</td>' + cells + '</tr>';
      }).join('');
      return '<div class="lcd-menu-header"><span>' + activeRef + '</span><small class="lcd-value">' +
        escapeHtml(cell) + '</small></div><table class="lcd-table-grid"><thead><tr><th>Tableur</th>' +
        heads + '</tr></thead><tbody>' + rows + '</tbody></table>';
    }

    function renderCalculator() {
      const state = calculatorState;
      const lcd = document.getElementById('lcd-cw');
      lcd.classList.toggle('lcd-off', !state.powered);
      lcd.style.setProperty('--lcd-contrast', state.settings.contrast);
      const status = ['D', 'R', 'G'][['DEG', 'RAD', 'GRAD'].indexOf(state.angleMode)] ?? 'D';
      const mode = state.settings.io.startsWith('natural') ? 'MATH' : 'LIGNE';
      document.getElementById('status-left-cw').textContent = status + '  ' + mode;
      document.getElementById('status-right-cw').textContent = [
        state.shift ? 'S' : '', state.verify ? 'Vérif.' : '', state.history.length ? '↑' : '',
      ].filter(Boolean).join(' ');
      const input = document.getElementById('input-cw');
      if (state.settings.io.startsWith('linear')) {
        const before = linearTokenText(state.tokens.slice(0, state.cursorPos));
        const after = linearTokenText(state.tokens.slice(state.cursorPos));
        input.innerHTML = escapeHtml(before) + '<span class="lcd-cursor"></span>' + escapeHtml(after);
      } else {
        input.innerHTML = renderTokensToMathHTML(state.tokens, state.cursorPos);
      }
      input.scrollLeft = input.scrollWidth;
      document.getElementById('result-cw').innerHTML = renderResultHTML(state);
      const menu = document.getElementById('menu-cw');
      const screen = state.activeMenu ? renderClassWizMenu(state.activeMenu) :
        state.appMode === 'EXTRA' ? renderClassWizExtra(state.extraApp) :
        state.appMode === 'SHEET' ? renderClassWizSheet(state) : '';
      menu.classList.toggle('hidden', !screen || !state.powered);
      menu.innerHTML = screen;
    }

    function selectMenuItem(idx, event) {
      event.stopPropagation();
      if (!calculatorState.activeMenu) return;
      calculatorState.activeMenu.selectedIndex = idx;
      confirmLcdMenuSelection(calculatorState);
      renderCalculator();
    }

    function selectSheetCell(r, c, event) {
      if (event) event.stopPropagation();
      const st = calculatorState;
      if (st.sheetEditing) {
        st.sheet[`${SHEET_COLS[st.sheetCol]}${st.sheetRow}`] = st.sheetBuffer;
        st.sheetEditing = false;
      }
      st.sheetRow = r;
      st.sheetCol = c;
      renderCalculator();
    }

    /* ============================================================================
       PRÉRÉGLAGES ÉDUCATIFS & DÉFIS ÉLÈVES
       ============================================================================ */
