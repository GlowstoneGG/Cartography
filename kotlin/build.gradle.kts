plugins {
    kotlin("jvm") version "2.4.10"
    `java-library`
}

group = "gg.glowstone"
version = "0.1.0-SNAPSHOT"

repositories {
    mavenCentral()
}

java {
    toolchain {
        languageVersion = JavaLanguageVersion.of(21)
    }
}

dependencies {
    testImplementation(kotlin("test"))
    testImplementation("org.jetbrains.kotlinx:kotlinx-serialization-json:1.9.0")
}

tasks.test {
    useJUnitPlatform()
    val testdata = layout.projectDirectory.dir("../testdata")
    inputs.dir(testdata)
    systemProperty("cartography.testdata", testdata.asFile.absolutePath)
}
