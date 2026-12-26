//go:build android

package main

/*
#include <jni.h>
#include <stdlib.h>
#include <string.h>

static char* wd_jstring_dup(JNIEnv* env, jstring s) {
    if (s == NULL) return NULL;
    const char* utf = (*env)->GetStringUTFChars(env, s, NULL);
    if (utf == NULL) return NULL;
    char* copy = strdup(utf);
    (*env)->ReleaseStringUTFChars(env, s, utf);
    return copy;
}
*/
import "C"

import (
	"unsafe"
)

// Java_ru_ordercontrol_waterdelivery_sync_NativeSync_sync вызывается WorkManager-воркером
// в фоне. Возвращает 1 при успешной синхронизации, 0 если нет токена/БД, -1 при ошибке.
//
//export Java_ru_ordercontrol_waterdelivery_sync_NativeSync_sync
func Java_ru_ordercontrol_waterdelivery_sync_NativeSync_sync(env *C.JNIEnv, _ C.jclass, dataDir C.jstring) C.jint {
	cstr := C.wd_jstring_dup(env, dataDir)
	if cstr == nil {
		return -1
	}
	defer C.free(unsafe.Pointer(cstr))
	dir := C.GoString(cstr)
	svc, err := newService(dir, false)
	if err != nil {
		return -1
	}
	defer svc.Close()
	svc.mu.Lock()
	defer svc.mu.Unlock()
	if svc.cfg.Token == "" || svc.resolvedURLLocked() == "" {
		return 0
	}
	if svc.syncLocked() {
		return 1
	}
	return -1
}
