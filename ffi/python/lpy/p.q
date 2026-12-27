/ p.q: Python inside L. From plain L, \l p.q finds your Python, opens its
/ library and loads the lPy installed there. Inside Python it attaches to the
/ running interpreter. L_PYTHON names the interpreter; else the one this file
/ was installed for; else the active virtualenv; else python3 on PATH.
/ L_PY_DIR overrides where lpy.so is.
.p.path:@[get;`.p.path;""]                                                      / A folder preset before this load, or the one an earlier load used
.p.mac:.z.o like"m*"                                                            / macOS spells the loader and its flags differently
.p.dl:{$[.p.mac;`:libSystem.B.dylib;`:libdl.so.2]2:x}                           / Bind one function of the system loader
.p.live:{[]0<>.p.dl[(`dlsym;"js";"j")][$[.p.mac;-2;0];"Py_IsInitialized"]}      / Is a Python already in this process
.p.ask:"\n"sv(                                                                  / What the interpreter is asked, once a load; no single quote may appear
  "import sys";                                                                 / Built in, so no file can stand in for it
  "if sys.path[:1]==[\"\"]:del sys.path[0]";                                    / Files where L was started must not replace Python's own
  "import os,os.path as o,sysconfig as c";                                      / Standard library only
  "from importlib import util as u,metadata as m";                              / Find packages without importing them
  "g=c.get_config_var;b=sys.base_prefix";                                       / Build settings, and the installation behind a virtualenv
  "d=(o.join(b,\"lib\"),b,g(\"LIBDIR\"),g(\"PYTHONFRAMEWORKPREFIX\"))";         / Its own folder first: a copied Python keeps the old build settings
  "n=[g(\"INSTSONAME\")or\"\",g(\"LDLIBRARY\")or\"\"];",                        / What the library may be called, by the build settings
   "n+=[o.basename(x)for x in n]";                                              / A framework gives a path: its last part is a name too
  "f=[o.join(x,y)for x in d if x for y in n if y[-2:]!=\".a\"",                 / Every folder with every name; a static archive cannot be opened
   "and o.isfile(o.join(x,y))]";                                                / Only those that exist
  "s=u.find_spec(\"lpy\")";                                                     / The installed lPy package, if any
  "r=list(s.submodule_search_locations or())if s else[]";                       / Its folders
  "r=[y for x in r for y in(o.join(x,\"_lib\"),o.dirname(x))]";                 / A wheel keeps lpy.so in _lib, a build tree beside the package
  "r=[x for x in r if o.isfile(o.join(x,\"lpy.so\"))]";                         / The folder that holds it
  "w=[x.version for x in m.distributions(name=\"l-native\")]";                  / The installed lPy release, for messages
  "v=\"%d.%d\"%sys.version_info[:2]",                                           / The Python version, as a wheel's name spells it
   "+\"t\"*(\"t\"in getattr(sys,\"abiflags\",\"\"))";                           / t: free-threaded, for which there is no lPy
  "a=[\"\\nlpy\",sys.executable,v]+[(x+[\"\"])[0]for x in(f,r,w)]";             / One marked line, on a line of its own
  "sys.stdout.flush()";                                                         / What start-up files printed goes first, so the last such line is ours
  "sys.stdout.buffer.write(os.fsencode(\"\\t\".join(a)+\"\\n\"))")              / Executable, version, library, folder, lPy release, as bytes
.p.own:{[f]d:"/"vs f;i:where(d like"lib*")&(next d)like"python3.*";             / The interpreter beside an installed copy: PREFIX/lib/python3.12/...
  $[count i;("/"sv(last i)#d),"/bin/",d 1+last i;""]}first -3#value{x}          / A lambda knows the file it was loaded from
.p.sq:{"'",ssr[x;"'";"'\\''"],"'"}                                              / Quote one word for the shell
.p.start:{[]                                                                    / Find Python and open its library for every module
  e:$[count e:getenv`L_PYTHON;e;                                                / The one that the user named
    (0<count .p.own)&0<count key hsym`$.p.own;.p.own;                           / Or the one this file belongs to, if it is still there
    count e:getenv`VIRTUAL_ENV;e,"/bin/python";"python3"];                      / Or the active virtualenv, or the first on PATH
  a:@[system;.p.sq[e]," -c ",.p.sq .p.ask;()];                                  / one output line per line that Python printed
  a:a where a like"lpy\t*";                                                     / Its own start-up files may print too
  if[not count a;'"python: cannot run ",e,": set L_PYTHON to your python3"];    / No such program, or it failed
  a:1_"\t"vs last a;.p.exe:a 0;m:a 1;                                           / Executable, version, library, folder, lPy release
  if[not count a 2;'"python: ",(a 0),                                           / A static build cannot be loaded into L
    " has no shared library: install libpython",m,                              / The package that adds it, by version
    " or set L_PYTHON to a Python that has one"];                               / What to do about it
  p:$[count .p.dir;.p.dir;a 3];                                                 / A folder named by hand wins
  if[not count p;'"python: ",$[any m~/:"3.",/:string 10+til 5;                  / The interpreter works but has no lPy
    "no lPy: run ",.p.sq[a 0],                                                  / The command; one path only, as an error holds 254 bytes
    " -m pip install --force-reinstall --no-deps l_native-*-1lpy-cp",           / A plain l-native of the same version has no lPy, so force it
      (m except"."),"-*.whl";                                                   / For this Python version
    (a 0)," is Python ",m,": lPy needs 3.10 to 3.14, not free-threaded: ",      / No wheel exists for any other
    "set L_PYTHON"]];                                                           / So another Python must be named
  if[(count .p.opened)&not .p.opened~a 2;                                       / Two Pythons cannot share a process
    '"python: this L already opened ",.p.opened,                                / The library that is in use
    ": restart L to use ",a 0];                                                 / A second try with the same library is fine
  g:.p.dl(`dlerror;"";"s");                                                     / Bound before the call it explains
  if[0=.p.dl[(`dlopen;"si";"j")][a 2;$[.p.mac;10i;258i]];                       / Open it now, its symbols visible to extension modules
    '"python: ",(string g[])," (",(a 0),")"];                                   / The loader says why it could not
  .p.opened:a 2;.p.dir:p;.p.wheel:a 4;}                                         / where lpy.so is, and which release, for the calls below
.p.opened:@[get;`.p.opened;""]                                                  / The library an earlier load opened
.p.ready:@[get;`.p.ready;0b]                                                    / Did an earlier load finish
.p.dir:$[count .p.path;.p.path;getenv`L_PY_DIR]                                 / Where lpy.so is, if named; read at every load, so a wrong name can be put right
if[not .p.ready|(0=count .p.opened)&.p.live[];.p.start[]]                       / Loaded already, or inside Python: nothing to find
.p.lib:$[count .p.dir;hsym `$(.p.dir,"/lpy");`:lpy]                             / Build the shared library handle or use the loader path
.p.old:{'"python: lPy ",@[get;`.p.wheel;""]," in ",                             / When lPy and L do not fit, name both sides
  @[get;`.p.exe;"this Python"]," is from another release than ",                / Inside Python no search ran, so there is no path to show
  "L ",string[.z.k]," (",x,"): ",                                               / L's release date, and the error as it came
  "install the lPy wheel of the release this L is from"}                        / What to do about it
.p.bind:{@[x 2:(`lpy_bind;1);y;.p.old]}@[{x 2:(`lpy_bind;1);x};.p.lib;          / Load the single-argument binder
  {$[x like"ffi:lpy-host*";.p.old x;'x]}]                                       / A library built for another L is refused by L itself
.p.e:.p.bind`e                                                                  / Run Python statements
.p.eval:.p.bind`eval                                                            / Evaluate an expression with conversion options
.p.get:.p.bind`get                                                              / Look up a Python name
.p.set:.p.bind`set                                                              / Publish an L value in Python
.p.import:.p.bind`import                                                        / Import a module or member
.p.call:.p.bind`call                                                            / Pass positional and keyword collections explicitly
.p.getattr:.p.bind`getattr                                                      / Read a Python attribute
.p.setattr:.p.bind`setattr                                                      / Assign a Python attribute
.p.repr:.p.bind`repr                                                            / Obtain the Python representation
.p.qeval:.p.bind`qeval                                                          / Evaluate and convert the result to L
.p.pyeval:.p.bind`pyeval                                                        / Evaluate and retain the Python object
.p.pyget:.p.bind`pyget                                                          / Fetch an object without conversion
.p.pyimport:.p.bind`pyimport                                                    / Import a Python object without conversion
.p.q2py:.p.bind`q2py                                                            / Wrap an L value for Python
.p.py2q:.p.bind`py2q                                                            / Convert a Python object to L
.p.qcallable:.p.bind`qcallable                                                  / Adapt a callable for L results
.p.pycallable:.p.bind`pycallable                                                / Adapt a callable for Python results
.p.into:.p.bind`into                                                            / Supply an L output buffer to Python
.p.pykw:.p.bind`pykw                                                            / Wrap one named argument
.p.pyarglist:.p.bind`pyarglist                                                  / Expand a positional sequence
.p.pykwargs:.p.bind`pykwargs                                                    / Expand a keyword dictionary
if[(count .p.opened)&not .p.ready;                                              / Start Python now, before anything can change which one
  .p.was:getenv`L_PYTHON;setenv[`L_PYTHON;.p.exe];                              / lPy starts this same interpreter, virtualenv included
  .p.err:@[{.p.e x;""};"";{x}];setenv[`L_PYTHON;.p.was];                        / Only for the start: later loads and child processes choose afresh
  if[count .p.err;'.p.err," (",.p.exe,")"]]                                     / Say which Python would not start
.p.path:.p.dir;.p.ready:1b                                                      / Every operation is bound, from this folder
