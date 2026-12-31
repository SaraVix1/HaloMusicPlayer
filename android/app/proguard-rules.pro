# Rust calls these by name, through JNA.
-keep class com.sun.jna.** { *; }
-keep class uniffi.** { *; }
-dontwarn java.awt.**
-keep class com.saravix.halo.Native { *; }
