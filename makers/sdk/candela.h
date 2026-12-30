/* What a manufacturer's module for Candela is written with in C and C++. Under the plain
 * Apache License 2.0, without conditions of Candela's. What each function does:
 * docs/makers/module.md in Candela's repository.
 *
 *   clang --target=wasm32 -nostdlib -O2 -Wl,--no-entry -o hub.wasm hub.c
 */
#ifndef CANDELA_H
#define CANDELA_H

#include <stddef.h>
#include <stdint.h>

#define CANDELA_IMPORT(name) __attribute__((import_module("candela_1"), import_name(#name)))
/* Before each function that Candela calls: CANDELA_EXPORT(candela_open) int32_t candela_open(int32_t len) */
#define CANDELA_EXPORT(name) __attribute__((export_name(#name)))

/* How a message goes out or comes in. */
enum {
    CANDELA_OUTPUT = 0,         /* an output report; to receive: an input report */
    CANDELA_FEATURE = 1,        /* a feature report */
    CANDELA_OUTPUT_CONTROL = 2, /* an output report on the control pipe; to receive: the input report with this id */
    CANDELA_DATA = 3,           /* bytes, for a device connected by bulk or serial */
};

/* What send and receive give back when it didn't work. */
enum {
    CANDELA_TIMED_OUT = -1,
    CANDELA_REFUSED = -2, /* not on the list in maker.json, or too slow for a fan */
    CANDELA_FAILED = -3,
    CANDELA_GONE = -4,
    CANDELA_WRONG = -5,
};

CANDELA_IMPORT(send) int32_t candela_send(int32_t how, const void *data, int32_t len);
CANDELA_IMPORT(receive) int32_t candela_receive(int32_t how, void *buffer, int32_t len, int32_t ms);
CANDELA_IMPORT(wait) void candela_wait(int32_t ms);
CANDELA_IMPORT(now) int64_t candela_now(void);
/* JSON */
CANDELA_IMPORT(describe) int32_t candela_describe(const char *json, int32_t len);
CANDELA_IMPORT(report) int32_t candela_report(const char *json, int32_t len);
CANDELA_IMPORT(draw) int32_t candela_drawing(const char *json, int32_t len);
/* Text */
CANDELA_IMPORT(fail) void candela_fail(const char *text, int32_t len);
CANDELA_IMPORT(log) void candela_log(const char *text, int32_t len);
/* Only in candela_update: the bytes to install, and how much of them is on the device. */
CANDELA_IMPORT(firmware) int32_t candela_firmware(uint32_t offset, void *buffer, int32_t len);
CANDELA_IMPORT(progress) void candela_progress(int32_t percent);

/* What a module exports, besides its memory (clang does that by itself). Only the first two
 * have to be there. 0 is success. */
void *candela_buffer(int32_t len);
int32_t candela_open(int32_t len);
int32_t candela_start(void);
int32_t candela_frame(int32_t len);
int32_t candela_stop(void);
int32_t candela_keepalive(void);
int32_t candela_option(int32_t len);
int32_t candela_resize(int32_t zone, int32_t leds);
int32_t candela_poll(void);
int32_t candela_fan(int32_t fan, int32_t percent);
int32_t candela_press(int32_t len);
int32_t candela_draw(int32_t len);
int32_t candela_touch(int32_t len);
int32_t candela_picture(int32_t len, int32_t screen);
int32_t candela_screen(int32_t screen, int32_t brightness);
int32_t candela_update(int32_t len);

#endif
