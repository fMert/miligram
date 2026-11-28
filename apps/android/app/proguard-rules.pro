# UniFFI generated bindings (JNA structs, callbacks, and library interface)
-keep class uniffi.** { *; }
-keep interface uniffi.** { *; }

# JNA native bridge
-dontwarn java.awt.**
-dontwarn javax.swing.**
-keep class com.sun.jna.** { *; }
-keep class * implements com.sun.jna.** { *; }
-keepclassmembers class * extends com.sun.jna.Structure {
    public <fields>;
    public <init>(...);
}

# UnifiedPush connector & Android components
-keep class org.unifiedpush.** { *; }
-keep class org.miligram.app.push.MiligramPushService { *; }
-keep class org.miligram.app.sync.MiligramSyncService { *; }
