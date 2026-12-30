/*
 * Counts a program's allocations per thread, for `npm --prefix web run
 * bench:service -- --allocs` (docs/research/service-performance.md). Linux with
 * glibc only; no part of Candela itself.
 *
 *   cc -O2 -shared -fPIC -o alloc-count.so scripts/alloc-count.c
 *   ALLOC_COUNT=/tmp/counts LD_PRELOAD=./alloc-count.so candela …
 *
 * The file holds SLOTS records of four 64-bit numbers, one per thread that ever
 * allocated: its thread id, how often it allocated (malloc, calloc, realloc,
 * aligned ones), the bytes it asked for, and one unused.
 */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <stdatomic.h>
#include <stddef.h>
#include <stdint.h>
#include <stdlib.h>
#include <sys/mman.h>
#include <sys/syscall.h>
#include <unistd.h>

#define SLOTS 4096

struct slot {
	_Atomic uint64_t tid, count, bytes, unused;
};

extern void *__libc_malloc(size_t);
extern void *__libc_calloc(size_t, size_t);
extern void *__libc_realloc(void *, size_t);
extern void *__libc_memalign(size_t, size_t);

static struct slot *slots;
static _Atomic unsigned next;
static __thread struct slot *mine __attribute__((tls_model("initial-exec")));

__attribute__((constructor)) static void start(void)
{
	const char *path = getenv("ALLOC_COUNT");
	if (!path)
		return;
	int fd = open(path, O_RDWR | O_CREAT | O_TRUNC, 0600);
	if (fd < 0)
		return;
	size_t len = SLOTS * sizeof(struct slot);
	if (ftruncate(fd, (off_t)len) == 0) {
		void *map = mmap(NULL, len, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
		if (map != MAP_FAILED)
			slots = map;
	}
	close(fd);
}

static inline void count(size_t n)
{
	if (!slots)
		return;
	if (!mine) {
		unsigned i = atomic_fetch_add(&next, 1);
		if (i >= SLOTS)
			return;
		mine = &slots[i];
		atomic_store_explicit(&mine->tid, (uint64_t)syscall(SYS_gettid), memory_order_relaxed);
	}
	atomic_fetch_add_explicit(&mine->count, 1, memory_order_relaxed);
	atomic_fetch_add_explicit(&mine->bytes, n, memory_order_relaxed);
}

void *malloc(size_t n)
{
	count(n);
	return __libc_malloc(n);
}

void *calloc(size_t a, size_t b)
{
	count(a * b);
	return __libc_calloc(a, b);
}

void *realloc(void *p, size_t n)
{
	count(n);
	return __libc_realloc(p, n);
}

void *memalign(size_t align, size_t n)
{
	count(n);
	return __libc_memalign(align, n);
}

void *aligned_alloc(size_t align, size_t n)
{
	count(n);
	return __libc_memalign(align, n);
}

int posix_memalign(void **out, size_t align, size_t n)
{
	count(n);
	void *p = __libc_memalign(align, n);
	if (!p)
		return ENOMEM;
	*out = p;
	return 0;
}
