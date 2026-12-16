#include <stdlib.h>
void _Unwind_Resume(void *p){ abort(); }
int _Unwind_RaiseException(void *p){ return 9; }
static void *slots[256]; static unsigned nslots=0;
int pthread_key_create(unsigned *k, void (*d)(void*)){ if(nslots>=256) return 1; *k=nslots++; return 0; }
void *pthread_getspecific(unsigned k){ return k<256?slots[k]:0; }
int pthread_setspecific(unsigned k, const void *v){ if(k>=256) return 1; slots[k]=(void*)v; return 0; }
int pthread_mutex_init(void *m, const void *a){ return 0; }
int pthread_mutex_lock(void *m){ return 0; }
int pthread_mutex_unlock(void *m){ return 0; }
int pthread_once(int *o, void (*f)(void)){ if(!*o){ *o=1; f(); } return 0; }
