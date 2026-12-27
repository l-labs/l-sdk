const vscode = require('vscode');                                               // the editor
const { spawn } = require('child_process');                                     // L runs beside the editor
const fs = require('fs'), path = require('path');                               // where the server's files are
const WORD = 'textDocument/';                                                   // how the server's methods begin

function range(r) {                                                             // a place, from the server's form
  return new vscode.Range(r.start.line, r.start.character,                      // both count from 0
    r.end.line, r.end.character);                                               // in UTF-16, as VS Code does
}                                                                               // both ends are set

class Server {                                                                  // L, answering over its standard input and output
  constructor(exe, script, fail) {                                              // start it
    this.fail = fail; this.next = 0; this.asked = new Map();                    // question -> what waits for its answer
    this.late = new Map(); this.data = Buffer.alloc(0);                         // changes not sent yet; bytes not read yet
    this.faults = vscode.languages.createDiagnosticCollection('l');             // the Problems view
    this.child = spawn(exe, [script, '-q'], { cwd: path.dirname(script),        // not the user's folder
      env: { ...process.env, QINIT: '/dev/null' },                              // so L runs no q.q
      stdio: ['pipe', 'pipe', 'ignore'], windowsHide: true });                  // no window either
    this.child.on('error', () => this.end());                                   // no such program
    this.child.on('exit', () => this.end());                                    // it ended, or is too old for the script
    this.child.stdin.on('error', () => {});                                     // exit tells the same
    this.child.stdout.on('data', d => this.read(d));                            // answers and faults
    setTimeout(() => this.up || this.child.kill(), 10000);                      // another program of this name
    this.ready = this.ask('initialize', { processId: process.pid,               // the first question
      rootUri: null, capabilities: {} }).then(answer => {                       // when it is answered:
      if (!answer) return;                                                      // L ended instead
      this.up = true; this.send({ method: 'initialized', params: {} });         // now files can go out
      vscode.workspace.textDocuments.forEach(d => this.open(d));                // those that are open already
    });                                                                         // later ones come through open
  }                                                                             // L is on its way
  send(message) {                                                               // one message with its header
    const body = Buffer.from(JSON.stringify({ jsonrpc: '2.0', ...message }));   // as bytes
    if (this.gone) return;                                                      // nobody reads it
    this.child.stdin.write(`Content-Length: ${body.length}\r\n\r\n`);           // bytes, not characters
    this.child.stdin.write(body);                                               // the message
  }                                                                             // the pipe keeps the order
  ask(method, params) {                                                         // a question; null if no answer comes
    return new Promise(done => {                                                // the answer resolves it
      if (this.gone) return done(null);                                         // L has ended
      this.asked.set(++this.next, done);                                        // its number
      this.send({ id: this.next, method, params });                             // out
    });                                                                         // read calls done
  }                                                                             // the caller awaits it
  read(data) {                                                                  // bytes come in any pieces
    this.data = Buffer.concat([this.data, data]);                               // with what was left
    for (;;) {                                                                  // each whole message
      const head = this.data.indexOf('\r\n\r\n');                               // the end of its headers
      const size = /Content-Length: (\d+)/i.exec(                               // its length
        head < 0 ? '' : this.data.toString('latin1', 0, head));                 // from the headers
      if (!size || this.data.length < head + 4 + +size[1]) return;              // wait for the rest
      const m = JSON.parse(this.data.toString('utf8', head + 4,                 // the message
        head + 4 + +size[1]));                                                  // and no byte more
      this.data = this.data.subarray(head + 4 + +size[1]);                      // the next one
      if (m.method === WORD + 'publishDiagnostics') this.show(m.params);        // a file's faults
      const done = this.asked.get(m.id); this.asked.delete(m.id);               // who asked
      if (done) done(m.error ? null : m.result);                                // an error shows nothing
    }                                                                           // look for another one
  }                                                                             // less than a message is left
  show({ uri, diagnostics }) {                                                  // a file's faults, or none
    this.faults.set(vscode.Uri.parse(uri), diagnostics.map(d => {               // instead of the last ones
      const one = new vscode.Diagnostic(range(d.range), d.message,              // in the words of the server
        d.severity - 1);                                                        // an error or a warning; VS Code counts from 0
      one.source = 'L'; return one;                                             // who says so
    }));                                                                        // VS Code draws the lines
  }                                                                             // the last list stands
  open(doc) {                                                                   // a file came up
    if (!this.up || doc.languageId !== 'q') return;                             // other files aren't ours
    this.send({ method: WORD + 'didOpen', params: { textDocument: {             // its text
      uri: doc.uri.toString(), languageId: 'q',                                 // as the server will name it
      version: doc.version, text: doc.getText() } } });                         // not what the disk has
  }                                                                             // L answers with its faults
  change(doc) {                                                                 // the user types
    if (!this.up || doc.languageId !== 'q') return;                             // perhaps in a Python file
    clearTimeout(this.timer); this.late.set(doc.uri.toString(), doc);           // the last text is enough
    this.timer = setTimeout(() => this.flush(), 200);                           // after a short rest
  }                                                                             // a pause of a fifth of a second
  flush() {                                                                     // send what changed
    for (const [uri, doc] of this.late) {                                       // each file once
      this.send({ method: WORD + 'didChange', params: {                         // the whole text
        textDocument: { uri, version: doc.version },                            // which file it was
        contentChanges: [{ text: doc.getText() }] } });                         // of now
    }                                                                           // one file is up to date
    this.late.clear();                                                          // all sent
  }                                                                             // L has what the user sees
  close(doc) {                                                                  // a file went away
    if (!this.up || doc.languageId !== 'q') return;                             // L never saw it
    this.late.delete(doc.uri.toString());                                       // no use now
    this.send({ method: WORD + 'didClose', params: {                            // forget it
      textDocument: { uri: doc.uri.toString() } } });                           // the server clears its faults
  }                                                                             // the text is gone there too
  async at(method, doc, position) {                                             // a question about a place in a file
    await this.ready; this.flush();                                             // about the text of now
    return this.ask(WORD + method, { position: { line: position.line,           // from 0
      character: position.character },                                          // in UTF-16
    textDocument: { uri: doc.uri.toString() } });                               // which file
  }                                                                             // null when L is gone
  end() {                                                                       // L isn't there any more
    if (this.gone) return;                                                      // error and exit can both come
    this.gone = true; this.asked.forEach(done => done(null));                   // nobody waits for ever
    this.faults.clear();                                                        // they would be out of date
    if (!this.closing) this.fail(!this.up);                                     // the user should know, once
  }                                                                             // no second try by itself
  dispose() {                                                                   // VS Code closes, or switches the extension off
    this.closing = true; this.faults.dispose();                                 // no message then
    this.child.kill();                                                          // our own process
  }                                                                             // nothing stays behind
}                                                                               // one Server for a window

function register(c, s) {                                                       // what VS Code may ask
  const L = vscode.languages, W = vscode.workspace;                             // short names
  c.subscriptions.push(s, W.onDidOpenTextDocument(d => s.open(d)),              // files
    W.onDidChangeTextDocument(e => s.change(e.document)),                       // typing
    W.onDidCloseTextDocument(d => s.close(d)),                                  // and the end of it
    L.registerHoverProvider('q', { async provideHover(d, p) {                   // the mouse rests on a name
      const r = await s.at('hover', d, p);                                      // its text
      return r && new vscode.Hover(new vscode.MarkdownString(                   // from L's manual
        r.contents.value));                                                     // or the function's source
    } }),                                                                       // VS Code places the box
    L.registerCompletionItemProvider('q', {                                     // names
      async provideCompletionItems(d, p) {                                      // while the user types
        const r = await s.at('completion', d, p);                               // null in a string
        return r && new vscode.CompletionList((r.items || []).map(x => {        // each name
          const one = new vscode.CompletionItem(x.label, x.kind - 1);           // VS Code counts from 0
          one.detail = x.detail; one.insertText = x.textEdit.newText;           // text and name
          one.range = range(x.textEdit.range); return one;                      // also what stands before a dot
        }), r.isIncomplete);                                                    // more names when more is typed
      } }, '.'),                                                                // a dot asks again
    L.registerSignatureHelpProvider('q', {                                      // the parameters of a call
      async provideSignatureHelp(d, p) {                                        // at [ and ;
        const r = await s.at('signatureHelp', d, p);                            // null outside of a call
        if (!r) return null;                                                    // nothing to show
        const help = new vscode.SignatureHelp();                                // one form
        help.signatures = r.signatures.map(x => {                               // f[a;b]
          const one = new vscode.SignatureInformation(x.label);                 // the whole
          one.parameters = x.parameters.map(q =>                                // each part
            new vscode.ParameterInformation(q.label)); return one;              // by name
        });                                                                     // names without types
        help.activeSignature = 0; help.activeParameter = r.activeParameter;     // the one that is due
        return help;                                                            // VS Code marks it
      } }, '[', ';'),                                                           // the signs that ask
    L.registerDefinitionProvider('q', { async provideDefinition(d, p) {         // F12
      const r = await s.at('definition', d, p);                                 // null: not in an open file
      return r && new vscode.Location(vscode.Uri.parse(r.uri), range(r.range)); // the name's place
    } }));                                                                      // of a function or a value
}                                                                               // all four are in place

function start(c) {                                                             // hover, completion and errors for q
  const exe = vscode.workspace.getConfiguration('l').get('path');               // the user's L
  const script = [__dirname, path.join(__dirname, '..', 'lsp')]                 // in the .vsix, or in the SDK's tree
    .map(d => path.join(d, 'lsp.q')).find(f => fs.existsSync(f));               // the first that is there
  if (!exe) return;                                                             // switched off
  if (!script || !fs.existsSync(path.join(path.dirname(script), 'names.txt')))  // an incomplete copy says so
    return vscode.window.showWarningMessage('No help for q files: this '        // rather than stay silent
      + 'extension lacks lsp.q or names.txt. Install it again. The debugger '   // what to do
      + 'works without them.');                                                 // both are packed with it
  register(c, new Server(exe, script, early =>                                  // one message, and the debugger goes on
    vscode.window.showWarningMessage(early                                      // before its first answer
      ? `No help for q files: "${exe}" isn't there or is too old. Set l.path` + // what to do
        ' to your L, or to nothing. The debugger works without it.'             // both ways
      : 'L\'s language server ended. Reload the window to start it again.')));  // it worked before
}                                                                               // start returns at once

exports.activate = c => {                                                       // a q file opened, or a debug session
  const at = s => new vscode.DebugAdapterServer(                                // Connect to the adapter inside L
    s.configuration.port || 4711, s.configuration.host || '127.0.0.1');         // Default to the local -e listener
  c.subscriptions.push(vscode.debug.registerDebugAdapterDescriptorFactory(      // Handle L launch configurations
    'l', { createDebugAdapterDescriptor: at }));                                // for the type l
  try { start(c); } catch (e) { console.error(e); }                             // whatever happens, the debugger stays
};                                                                              // both parts are on
exports.deactivate = () => {};                                                  // VS Code owns cleanup
