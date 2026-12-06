#version 330 core

in vec2 v_uv;
in vec4 v_color;

uniform sampler2D u_font;

out vec4 fragcolor;

void main() {
    // Solid quads carry a negative U; text samples the glyph atlas.
    float alpha = v_uv.x < 0.0 ? 1.0 : texture(u_font, v_uv).r;
    fragcolor = vec4(v_color.rgb, v_color.a * alpha);
}
