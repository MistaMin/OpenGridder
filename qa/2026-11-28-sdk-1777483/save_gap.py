import ctypes as C, json, math, sys, time
lib=C.CDLL(sys.argv[1]); P,U=C.c_void_p,C.c_uint32; F=C.POINTER(C.c_float)
def fn(n,r,*a):
    f=getattr(lib,'ag_insert_'+n); f.argtypes=list(a); f.restype=r; return f
create=fn('create',P); destroy=fn('destroy',None,P); prepare=fn('prepare',C.c_bool,P,C.c_double,U,U)
connect=fn('connect',C.c_bool,P,C.c_char_p); connected=fn('connected',C.c_bool,P)
avail=fn('num_available_plugins',U,P); loaded=fn('num_loaded_plugins',U,P)
ext=fn('get_available_plugin_ext',C.c_bool,P,U,C.c_char_p,U,C.c_char_p,U,C.c_char_p,U,C.c_char_p,U,C.c_char_p,U)
load=fn('load_plugin',C.c_bool,P,U); count=fn('param_count',U); pname=fn('param_name',C.c_bool,P,U,C.c_char_p,U)
setp=fn('set',C.c_bool,P,U,C.c_double); save=fn('save',U,P,C.c_char_p,U)
process=fn('process',C.c_bool,P,C.POINTER(F),C.POINTER(F),U,U,C.c_bool); poll=fn('poll_param',C.c_bool,P,C.POINTER(U),C.POINTER(C.c_double))
p=create(); assert prepare(p,48000,256,2); assert connect(p,b'127.0.0.1:56000')
d=(C.c_float*256)(*[0.1]*256); l=(C.c_float*256)(); r=(C.c_float*256)(); ins=(F*2)(d,d); outs=(F*2)(l,r)
def run(n=200):
    i=U(); v=C.c_double()
    for _ in range(n):
        process(p,ins,outs,2,256,False); time.sleep(.005)
        while poll(p,C.byref(i),C.byref(v)): pass
def wait(cond):
    end=time.monotonic()+40
    while not cond():
        assert time.monotonic()<end,'timeout'; run(5)
wait(lambda: connected(p) and avail(p)>0)
b=[C.create_string_buffer(256) for _ in range(5)]; idx=None
for k in range(avail(p)):
    ext(p,k,b[0],256,b[1],256,b[2],256,b[3],256,b[4],256)
    if b[0].value==b'AULowpass': idx=k
assert idx is not None; assert load(p,idx); wait(lambda: loaded(p)==1); run()
def slot(label):
    nm=C.create_string_buffer(256)
    for i in range(count()):
        pname(p,i,nm,256)
        if label in nm.value.lower(): return i,nm.value.decode()
wait(lambda: slot(b'cutoff') is not None); i,name=slot(b'cutoff'); run()
def settings():
    n=save(p,None,0); buf=C.create_string_buffer(n+4096); m=save(p,buf,n+4096)
    return json.loads(buf.raw[:m])['loadedPlugins'][0][2]
print('slot',i,name)
s0=settings(); assert setp(p,i,0.2); s1=settings(); run(); s2=settings()
print('save right after the change, no audio block: change saved =', s1!=s0)
print('save after audio ran:                        change saved =', s2!=s0)
destroy(p)
