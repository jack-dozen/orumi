cbuffer FxUniforms : register(b0) {
    float4 p0;      // x=t, y=mode(0=contagion,1=outline), z=sw, w=sh
    float4 p1;      // x=fw, y=fh, z=lw, w=lh
    float4 p2;      // x=glow, y=lineW, z=sdRange, w=seed
    float4 cropOld; // xy=offset, zw=scale (fit-mode mapped)
    float4 cropNew; // xy=offset, zw=scale (fit-mode mapped)
    float4 ember;   // rgb = new palette's most vivid colour (lifted)
    float4 ink;     // rgb = new palette's lightest tone
    float4 bgColor; // rgb = desktop background colour, a = 1.0 if Tile mode
};

Texture2D oldTex   : register(t0);
Texture2D newTex   : register(t1);
Texture2D fieldTex : register(t2);
Texture2D lineTex  : register(t3);

SamplerState sampLinear : register(s0);
SamplerState sampPoint  : register(s1);

static const float PI = 3.14159265;
static const float CELL = 4.0;

struct VSOut {
    float4 pos : SV_Position;
    float2 uv  : TEXCOORD0;
};

VSOut VSMain(uint id : SV_VertexID) {
    float2 uv = float2((id << 1) & 2, id & 2);
    VSOut o;
    o.pos = float4(uv * float2(2.0, -2.0) + float2(-1.0, 1.0), 0.0, 1.0);
    o.uv = uv;
    return o;
}

float escena(float x) {
    x = saturate(x);
    return x * x * (3.0 - 2.0 * x);
}

float hash(float2 p) {
    return frac(sin(dot(p, float2(127.1, 311.7)) + p2.w * 13.17) * 43758.5453);
}

float luma(float3 c) {
    return dot(c, float3(0.299, 0.587, 0.114));
}

float2 cam(float2 uv, float z) {
    return 0.5 + (uv - 0.5) / z;
}

bool inUnit(float2 uv) {
    return uv.x >= 0.0 && uv.x <= 1.0 && uv.y >= 0.0 && uv.y <= 1.0;
}

bool isLetterboxed() {
    if (bgColor.a > 0.5) {
        return false;
    }
    return cropNew.x < -0.001 || cropNew.y < -0.001
        || (cropNew.x + cropNew.z) > 1.001 || (cropNew.y + cropNew.w) > 1.001;
}

float3 sampleImg(Texture2D tex, float2 uv) {
    if (bgColor.a > 0.5) {
        return tex.SampleLevel(sampLinear, frac(uv), 0.0).rgb;
    }
    if (!inUnit(uv)) {
        return bgColor.rgb;
    }
    return tex.SampleLevel(sampLinear, uv, 0.0).rgb;
}

float3 oldAt(float2 uv) {
    return sampleImg(oldTex, cropOld.xy + uv * cropOld.zw);
}

float2 newUv(float2 uv, float z) {
    return cropNew.xy + cam(uv, z) * cropNew.zw;
}

float s16(float2 texel) {
    float2 lw_lh = p1.zw;
    texel = clamp(texel, float2(0.0, 0.0), lw_lh - 1.0);
    float4 f = lineTex.SampleLevel(sampPoint, (texel + 0.5) / lw_lh, 0.0);
    return (floor(f.g * 255.0 + 0.5) * 256.0 + floor(f.b * 255.0 + 0.5)) / 65535.0;
}

float surface(float2 tuv) {
    float2 p = tuv * p1.zw - 0.5;
    float2 i = floor(p);
    float2 f = p - i;
    return lerp(lerp(s16(i), s16(i + float2(1.0, 0.0)), f.x),
                lerp(s16(i + float2(0.0, 1.0)), s16(i + float2(1.0, 1.0)), f.x), f.y);
}

float arrivalAt(float2 c) {
    float2 fw_fh = p1.xy;
    c = clamp(c, float2(0.0, 0.0), fw_fh - 1.0);
    float4 f = fieldTex.SampleLevel(sampPoint, (c + 0.5) / fw_fh, 0.0);
    return (floor(f.r * 255.0 + 0.5) * 256.0 + floor(f.g * 255.0 + 0.5)) / 65535.0;
}

float3 contagion(float2 uv) {
    static const float LIFE = 0.05;
    float t = p0.x;
    float glow = p2.x;
    float energy = sin(PI * t);
    float T = escena(t) * (1.0 + LIFE + 0.01) - 0.01;
    float s = surface(uv);
    float2 cell = floor(uv * p1.xy);
    float a = arrivalAt(cell);
    float flick = hash(cell);
    float3 hot = lerp(ember.rgb, float3(1.0, 1.0, 1.0), 0.18);
    float zoom = isLetterboxed() ? 1.0 : (1.0 + 0.025 * (1.0 - escena(t)));
    float3 c;
    if (a > T) {
        c = oldAt(uv);
        float ahead = a - T;
        if (flick > 0.985 && ahead < 0.02) {
            c = lerp(c, hot, (1.0 - ahead / 0.02) * 0.8 * glow * step(0.0, T));
        }
    } else {
        c = sampleImg(newTex, newUv(uv, zoom));
        bool edge = max(max(arrivalAt(cell + float2(1.0, 0.0)), arrivalAt(cell - float2(1.0, 0.0))),
                        max(arrivalAt(cell + float2(0.0, 1.0)), arrivalAt(cell - float2(0.0, 1.0)))) > T;
        float life = saturate((T - a) / LIFE);
        float burn = (1.0 - life) * (1.0 - life) * (edge ? 1.0 : 0.55);
        c = lerp(c, hot, burn * (0.55 + 0.45 * flick) * 0.85 * glow);
    }
    return c + ember.rgb * 0.22 * glow * energy * exp(-abs(s - T) / 0.006);
}

float3 outline(float2 uv) {
    float t = p0.x;
    float sw = p0.z;
    float sh = p0.w;
    float fw = p1.x;
    float lineW = p2.y;
    float sdRange = p2.z;
    bool tiled = bgColor.a > 0.5;
    bool lb = isLetterboxed();

    float zCh = lb ? 1.0 : (1.0 + 0.03 * (1.0 - escena(t)));
    float zBg = lb ? 1.0 : (1.0 + 0.015 * (1.0 - escena(t)));

    float2 nuvCh = newUv(uv, zCh);
    bool chValid = tiled || inUnit(nuvCh);
    float2 maskUvCh = tiled ? frac(nuvCh) : saturate(nuvCh);

    float4 f = fieldTex.SampleLevel(sampLinear, maskUvCh, 0.0);
    float sdPx = (f.b * 2.0 - 1.0) * sdRange * sw * zCh / (fw * max(cropNew.z, 1e-4));
    float fw_sd = max(fwidth(sdPx), 1e-3);
    float inside = chValid ? saturate(0.5 - sdPx / fw_sd) : 0.0;

    float back = escena(t / 0.18);
    float3 st = oldAt(uv);
    st = lerp(st, luma(st).xxx, 0.25 * back) * (1.0 - 0.2 * back);

    float2 grid = float2(sw, sh) / CELL;
    float2 cuv = (floor(uv * grid) + 0.5) / grid;

    float2 cNuvCh = newUv(cuv, zCh);
    float2 cMaskCh = tiled ? frac(cNuvCh) : saturate(cNuvCh);
    float Ti = escena((t - 0.32) / 0.32) * 1.02 - 0.01;
    float3 cIn = (chValid && fieldTex.SampleLevel(sampLinear, cMaskCh, 0.0).g <= Ti)
        ? sampleImg(newTex, nuvCh)
        : st;

    float2 cNuvBg = newUv(cuv, zBg);
    float2 cMaskBg = tiled ? frac(cNuvBg) : (lb ? cuv : saturate(cNuvBg));
    float To = escena((t - 0.45) / 0.50) * 1.02 - 0.01;
    float3 cOut = surface(cMaskBg) <= To
        ? sampleImg(newTex, newUv(uv, zBg))
        : st;

    float3 c = lerp(cOut, cIn, inside);

    float drawP = escena((t - 0.02) / 0.33);
    float lp = chValid ? lineTex.SampleLevel(sampLinear, maskUvCh, 0.0).r : 0.0;
    float fade = 1.0 - escena((t - 0.45) / 0.25);
    if (lp > 0.0 && lp <= drawP && fade > 0.0) {
        float d = abs(sdPx) - lineW * 0.5;
        float core = saturate(0.5 - d / fw_sd);
        c = lerp(c, ink.rgb, core * 0.75 * fade);
    }
    return c;
}

float4 PSMain(VSOut i) : SV_Target {
    if (p0.x <= 0.0001) {
        return float4(oldAt(i.uv), 1.0);
    }
    if (p0.x >= 0.9999) {
        return float4(sampleImg(newTex, cropNew.xy + i.uv * cropNew.zw), 1.0);
    }
    float3 c = (p0.y < 0.5) ? contagion(i.uv) : outline(i.uv);
    return float4(saturate(c), 1.0);
}