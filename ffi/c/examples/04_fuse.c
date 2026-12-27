// 04_fuse: sum x*y in one parallel pass, over columns that stay compressed.
// wdot splits the lanes into tiles of 1024. l_pfor hands the tiles to L's
// worker pool, l_read decodes only the tile at hand, and the partial sums
// are added in tile order, so every worker count gives the same bits.
//   BUILD  cc -O3 -fPIC -shared -fvisibility=hidden -I ..
//            04_fuse.c -o 04_fuse.so
//          (on macOS add -undefined dynamic_lookup)
//   RUN    l -q < 04_fuse.q
#include <l.h>                                                                  // the SDK: plugin entry, l_read and l_pfor
#include <math.h>                                                               // isnan, and NAN for L_NULL_F64
#include <stdlib.h>                                                             // Allocate one double per tile
#include <string.h>                                                             // Copy counted error text
#define R return                                                                // Return the SDK status unchanged on failure
#define DO(x) do{l_status st=(x);if(st)R st;}while(0)                           // Keep the first error
L_ABI()                                                                         // One ABI witness for both signs of the arity
enum{B=1024};                                                                   // Fixed lane boundaries at every worker count
typedef double F;                                                               // Accumulate in double precision
typedef union{uint8_t g[B];int16_t h[B];int32_t i[B];int64_t j[B];              // Integer lanes
 float e[B];} Buf;                                                              // F64 reads go straight to the destination
typedef struct{l_val v;l_meta m;F a;} Arg;                                      // Borrowed value, facts and atom
typedef struct{l_ctx *ct;Arg x[2];F *p;int nn;} Job;                            // Shared until the join
static l_status bad(l_err *er,l_status st,const char *s){                       // L traps this text
 if(er)memcpy(er->message,s,er->len=strlen(s));                                 // Short literals only
 R st;}                                                                         // No result handle on failure
#define CV(x) for(size_t k=0;k<n;k++)d[k]=(x)                                   // Dispatch once per window
#define WI(v,z) CV(nn||(v)!=(z)?(F)(v):L_NULL_F64)                              // Test before rounding to F
static l_status rd(l_ctx *ct,Arg *x,size_t lo,size_t n,F *d,l_err *er){         // Widen
 l_type t=x->m.type;int nn=x->m.flags&L_NO_NULLS;                               // Only a proven fact skips nulls
 Buf b;void *p=t==L_F64?(void*)d:(void*)&b;                                     // Read at the original width
 if(x->m.kind==L_ATOM)DO(l_unbox(ct,x->v,t,p,er));                              // One lane at entry
 else DO(l_read(ct,x->v,lo,t,n,p,er));                                          // Raw or stored, only this window
 switch(t){                                                                     // Convert integer nulls to NaN, leave floating NaNs intact
 case L_BOOL:case L_BYTE:CV(b.g[k]);break;                                      // Zero is data
 case L_I16:WI(b.h[k],L_NULL_I16);break;                                        // Short
 case L_I32:WI(b.i[k],L_NULL_I32);break;                                        // Int
 case L_I64:WI(b.j[k],L_NULL_I64);break;                                        // Adjacent longs may round to -2^63
 case L_F32:CV(b.e[k]);break;                                                   // Real
 case L_F64:break;}                                                             // Already in d
 R L_OK;}                                                                       // All n lanes ready
static l_status dot(size_t lo,size_t hi,void *u,l_err *er){                     // One disjoint tile
 Job *c=u;size_t n=hi-lo;F a[2][B],s=0;                                         // Private scratch, short final tile
 for(int i=0;i<2;i++){Arg *x=c->x+i;F *d=a[i];                                  // Same path for both operands
  if(x->m.kind==L_ATOM){CV(x->a);}                                              // Broadcast a non-null atom
  else DO(rd(c->ct,x,lo,n,d,er));}                                              // Never publish a failed read
 F *x=a[0],*y=a[1];                                                             // Contiguous lanes
 if(c->nn)for(size_t i=0;i<n;i++)s+=x[i]*y[i];                                  // Both inputs known clean
 else for(size_t i=0;i<n;i++)if(!isnan(x[i])&&!isnan(y[i]))s+=x[i]*y[i];        // Skip null pairs
 c->p[lo/B]=s;R L_OK;}                                                          // One store per tile, independent of scheduling
L_PLUGIN(wdot){                                                                 // Negative arity shows stored columns, positive shows plain ones
 if(len!=2)R bad(err,L_ARG,"rank");                                             // Check before indexing args
 Job c={.ct=ctx,.nn=1};size_t n=0;int vec=0,na=0;F s=0;                         // Empty sum is zero
 for(int i=0;i<2;i++){Arg *x=c.x+i;l_meta *m=&x->m;                             // Inspect each operand once
  x->v=args[i];DO(l_info(ctx,x->v,m,err));                                      // No scan or realization
  l_type t=m->type;                                                             // Only numeric atoms and vectors
  if((m->kind!=L_ATOM&&m->kind!=L_VECTOR)||                                     // Reject lists and tables
     (t!=L_BOOL&&(t<L_BYTE||t>L_F64)))R bad(err,L_TYPE,"type");                 // No temporals
  if(m->kind==L_ATOM){DO(rd(ctx,x,0,1,&x->a,err));                              // Unbox once
   na|=isnan(x->a);continue;}                                                   // Validate the other input even on null
  if(vec&&n!=m->len)R bad(err,L_RANGE,"length");                                // No implicit vector extension
  vec=1;n=m->len;c.nn&=t<=L_BYTE||(m->flags&L_NO_NULLS);}                       // Both inputs must be known clean
 if(!vec)s=na?L_NULL_F64:c.x[0].a*c.x[1].a;                                     // sum of a null atom is null
 else if(n&&!na){size_t k=1+(n-1)/B;                                            // A broadcast null gives an all-null sum
  c.p=malloc(k*sizeof(F));if(!c.p)R bad(err,L_LIMIT,"wsfull");                  // One slot per tile
  l_status st=l_pfor(ctx,n,B,dot,&c,err);                                       // Joins all callbacks even on error
  if(!st)for(size_t i=0;i<k;i++)s+=c.p[i];                                      // Merge in increasing lane order
  free(c.p);if(st)R st;}                                                        // Discard partial results on failure
 R l_atom(ctx,L_F64,&s,out,err);}                                               // Return an owned float to L
