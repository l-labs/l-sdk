// 02_embed: run L inside this process, with no server and no socket.
// l_start boots the one interpreter a process can have, L_HOST_OPTS opens a
// connection to it, and queries run on the calling thread.
//   BUILD  cc -O3 -std=c99 -I $L_SDK/include -o 02_embed 02_embed.c
//             -L $L_SDK/lib -lembedl -pthread -Wl,-rpath,$L_SDK/lib
//   RUN    ./02_embed
#include <l.h>                                                                  // the SDK: contexts, connections, values
#include <stdio.h>                                                              // printf and puts report each check
#define R return                                                                // Early exit on the first failed check
#define DO(x) do{if((st=(x)))goto err;}while(0)                                 // Keep the failed call's diagnostic
#define EV(q,x) DO(l_eval(cn,L_STR(q),&(x),&er))                                // Evaluate a literal on the host
#define CK(x,s) do{if(!ck((x),s,__LINE__))R 1;}while(0)                         // Check before the next use
static int ck(int b,const char *s,int ln){                                      // One line per check
 if(b)printf("  ok   %s\n",s);                                                  // a passed check is shown too, so a run can be followed
 else printf("  FAIL %s   (%s:%d)\n",s,__FILE__,ln);                            // First mismatch
 R b;}                                                                          // Pass the result to CK
static int run(l_ctx *ct){                                                      // All handles live until main calls l_stop
 l_conn_opts co=L_HOST_OPTS;l_conn *cn;l_err er;l_status st;                    // No socket
 l_val v,fn,t,w,a[2];l_meta m;l_slice b;l_bytes s;                              // Values, metadata and borrows
 int64_t j;double f;uint8_t k;                                                  // Exact destinations for l_unbox
 DO(l_open(ct,&co,&cn,&er));                                                    // Stay on the thread that started L
 EV("sum til 100",v);                                                           // The result belongs to ct
 CK(v!=0,"l_eval(\"sum til 100\") returned a value");                           // Nonzero handle
 CK(!l_unbox(ct,v,L_I64,&j,&er),"the result is a long atom");                   // Check and copy
 CK(j==4950,"sum til 100 == 4950");                                             // Zero through 99
 EV("2.5*4",v);                                                                 // Reusing v leaves the previous handle in ct
 DO(l_unbox(ct,v,L_F64,&f,&er));                                                // Copy one double
 CK(f==10,"2.5*4 == 10f, read with l_unbox");                                   // Exact product
 EV("`a`b`c",v);DO(l_info(ct,v,&m,&er));                                        // Inspect the vector before reading
 CK(m.kind==L_VECTOR&&m.type==L_SYM&&m.len==3,"`a`b`c is a symbol vector of 3");// Shape
 DO(l_read(ct,v,0,L_SYM,1,&s,&er));                                             // The first name borrows v
 CK(s.len==1&&*s.data=='a',"first symbol is `a");                               // Counted bytes
 v=0;st=l_eval(cn,L_STR("1+`a"),&v,&er);                                        // Failure preserves the output
 CK(st==L_ENGINE&&!v,"a type error answers 0");                                 // L rejected the expression
 CK(er.len!=0,"l_err carries the message");                                     // Text belongs to er
 printf("       error was: %.*s\n",L_ERR_ARG(er));                              // No trailing NUL required
 l_bytes sy[]={L_STR("IBM"),L_STR("MSFT"),L_STR("IBM")};                        // Three symbols
 double px[]={10,20,30};                                                        // Prices in the same order
 l_column cs[]={{L_STR("sym"),0},{L_STR("px"),0}};                              // Field names and handles
 DO(l_array(ct,L_SLICE(L_SYM,sy,3),L_NONE,&cs[0].col,&er));                     // Copy names
 DO(l_array(ct,L_SLICE(L_F64,px,3),L_NONE,&cs[1].col,&er));                     // Copy prices
 DO(l_table(ct,cs,2,0,&t,&er));DO(l_info(ct,t,&m,&er));                         // No key columns
 CK(m.kind==L_TABLE,"l_table built a table");                                   // A plain table
 EV("{trade::x; count x}",fn);                                                  // Bind the C table in L
 DO(l_call(cn,L_FN(fn),&t,1,&v,&er));                                           // L borrows t
 DO(l_unbox(ct,v,L_I64,&j,&er));                                                // Read the row count
 CK(j==3,"the interpreter sees three rows");                                    // Two IBM and one MSFT
 EV("exec sum px from trade where sym=`IBM",v);                                 // Query the same table
 DO(l_unbox(ct,v,L_F64,&f,&er));                                                // Float total
 CK(f==40,"exec sum px … where sym=`IBM == 40f");                               // 10 + 30
 EV("([]a:1 2 3;b:`x`y`z)",a[0]);                                               // Original table
 DO(l_dumps(ct,a[0],L_CLASSIC,&w,&er));                                         // One classic IPC frame
 DO(l_span(ct,w,L_BYTE,&b,NULL,&er));                                           // Borrow until w is dropped
 CK(b.type==L_BYTE,"l_dumps gives a byte vector");                              // Frame payload
 printf("       wire size: %zu bytes\n",b.len);                                 // Include the IPC header
 DO(l_loads(ct,L_BYTES(b.data,b.len),&a[1],&er));                               // Decode while w lives
 DO(l_info(ct,a[1],&m,&er));                                                    // Inspect the decoded table
 CK(m.kind==L_TABLE,"round-trip is still a table");                             // Same shape
 EV("{x~y}",fn);DO(l_call(cn,L_FN(fn),a,2,&v,&er));                             // Match both tables in L
 DO(l_unbox(ct,v,L_BOOL,&k,&er));                                               // Boolean result
 CK(k==1,"l_loads(l_dumps x) ~ x");                                             // Same contents
 R 0;                                                                           // All checks passed
err:fprintf(stderr,"%s %.*s\n",l_status_name(st),L_ERR_ARG(er));                // SDK failure
 R 1;}                                                                          // main stops ct on either path
int main(void){                                                                 // One embedded interpreter per process
 l_opts op=L_EMBED_OPTS;l_ctx *ct;l_err er;op.workers=1;                        // One worker
 puts("02_embed — embedding");                                                  // Example banner
 if(l_start(&op,&ct,&er))                                                       // Boot the shared provider
  R fprintf(stderr,"  FATAL l_start failed: %.*s\n",L_ERR_ARG(er)),1;           // No ct
 puts("  ok   l_start");                                                        // Ready for host calls
 int rc=run(ct);                                                                // All reads finish before stop
 if(l_stop(ct)||rc)R puts("02_embed: 1 FAILURE(S)"),1;                          // Free handles and host
 l_status st=l_start(&op,&ct,&er);                                              // Never use a stopped connection
 if(!st)l_stop(ct);                                                             // Unexpected restart
 CK(st==L_CLOSED,"l_start after l_stop returns L_CLOSED");                      // Stop is final
 R puts("02_embed: PASS"),0;}                                                   // run_all.sh reads the status, a person this line
